//! Bounded RDFa evaluation state for one document.

use std::collections::BTreeMap;

use rdf_reasoning::{
    RDF_XML_LITERAL_MAX_BYTES, RdfXmlCanonicalError,
    canonicalize_xml10_fragment_with_namespace_context,
};

use crate::budget::{RETAINED_ENTRIES, RETAINED_TEXT};
use crate::buffers::ProcessorBuffers;
use crate::curie::InitialContext;
use crate::datetime::TimeDatatype;
use crate::declared::DeclaredPrefixes;
use crate::document_type::DocumentType;
use crate::emit::emit_literals;
use crate::expansion::Expansion;
use crate::frame::{Frame, LiteralContent, current_subject};
use crate::host::Host;
use crate::lists::{self, Lists};
use crate::outbox::Outbox;
use crate::terms::literal;
use crate::{Config, Error, initial_context};

/// Open element frames, list mappings and literal capture buffers.
///
/// Open text literals share one buffer and open XML literals share one
/// fragment buffer; both are bounded by the document byte limit and the
/// XML literal limit respectively.
pub(crate) struct Processor {
    pub(crate) config: Config,
    pub(crate) host: Host,
    pub(crate) initial: InitialContext,
    pub(crate) frames: Vec<Frame>,
    pub(crate) lists: Lists,
    /// Present if the caller asked for them.
    pub(crate) declared: Option<DeclaredPrefixes>,
    // bounded: text of open literal properties, capped by the byte limit.
    pub(crate) text: String,
    pub(crate) pending_literals: usize,
    // bounded: markup of open XML literals, capped by RDF_XML_LITERAL_MAX_BYTES.
    pub(crate) xml_fragment: String,
    pub(crate) open_xml_literals: usize,
}

impl Processor {
    /// A processor in the emptied buffers of an earlier one.
    pub(crate) fn new(config: Config, host: Host, buffers: ProcessorBuffers) -> Self {
        Self {
            lists: Lists::new(&config, buffers.lists),
            declared: config.declared_prefix_bytes.map(DeclaredPrefixes::new),
            config,
            host,
            initial: buffers.initial.unwrap_or_else(initial_context::prefixes),
            frames: buffers.frames,
            text: buffers.text,
            pending_literals: 0,
            xml_fragment: buffers.xml_fragment,
            open_xml_literals: 0,
        }
    }

    /// The emptied buffers and the initial context.
    pub(crate) fn into_buffers(mut self) -> ProcessorBuffers {
        self.frames.clear();
        self.frames.shrink_to(RETAINED_ENTRIES);
        for text in [&mut self.text, &mut self.xml_fragment] {
            text.clear();
            text.shrink_to(RETAINED_TEXT);
        }
        ProcessorBuffers {
            initial: Some(self.initial),
            frames: self.frames,
            lists: self.lists.into_scopes(),
            text: self.text,
            xml_fragment: self.xml_fragment,
        }
    }

    /// Whether no element is open.
    pub(crate) fn is_outside_root(&self) -> bool {
        self.frames.is_empty()
    }

    /// Record character data with its markup spelling and decoded value.
    pub(crate) fn characters(&mut self, markup: &[&str], decoded: &str) -> Result<(), Error> {
        if self.open_xml_literals > 0 {
            self.capture(markup)?;
        }
        if self.pending_literals > 0 {
            self.text.push_str(decoded);
        }
        Ok(())
    }

    /// Append the text of a reference to a declared entity.
    pub(crate) fn replacement(&mut self, text: &str) -> Result<(), Error> {
        let mut markup = String::new();
        if self.captures_xml() {
            DocumentType::escape(&mut markup, text);
        }
        self.characters(&[&markup], text)
    }

    /// Append markup to the open XML literals.
    pub(crate) fn capture(&mut self, pieces: &[&str]) -> Result<(), Error> {
        if self.open_xml_literals == 0 {
            return Ok(());
        }
        for piece in pieces {
            if piece.len() > RDF_XML_LITERAL_MAX_BYTES - self.xml_fragment.len() {
                return Err(RdfXmlCanonicalError::InputTooLarge.into());
            }
            self.xml_fragment.push_str(piece);
        }
        Ok(())
    }

    /// Close the innermost element, whose qualified name is `name`.
    pub(crate) fn end(&mut self, name: &str, out: &mut Outbox) -> Result<(), Error> {
        let frame = self
            .frames
            .last_mut()
            .ok_or(Error::Syntax("unexpected closing element"))?;
        if let Some(pending) = frame.pending.take() {
            let content = match pending.content {
                LiteralContent::Text(start) => {
                    out.expansion.charge(self.text.len() - start)?;
                    let content = self.text[start..].to_owned();
                    self.pending_literals -= 1;
                    if self.pending_literals == 0 {
                        self.text.clear();
                    }
                    content
                }
                LiteralContent::Xml(start) => {
                    let context = self.xml_namespace_context();
                    let names: usize = context.iter().map(|(p, n)| p.len() + n.len()).sum();
                    let bytes = self.xml_fragment.len() - start + names;
                    out.expansion.charge(bytes * Expansion::READ_AGAIN)?;
                    let content = canonicalize_xml10_fragment_with_namespace_context(
                        &self.xml_fragment[start..],
                        &context,
                    )?;
                    self.open_xml_literals -= 1;
                    if self.open_xml_literals == 0 {
                        self.xml_fragment.clear();
                    }
                    content
                }
            };
            let datatype = if pending.time_datatype {
                TimeDatatype::implied(&content)
            } else {
                pending.datatype
            };
            if let Some(cells) = pending.list_cells {
                let object = literal(content, datatype, &self.frames)?;
                for cell in cells {
                    lists::first(cell, object.clone(), out)?;
                }
            } else {
                emit_literals(
                    &self.frames,
                    &pending.properties,
                    datatype,
                    content,
                    self.host,
                    out,
                )?;
            }
        }
        self.capture(&["</", name, ">"])?;
        self.lists.close(current_subject(&self.frames), out)?;
        self.frames.pop();
        Ok(())
    }

    fn xml_namespace_context(&self) -> Vec<(&str, &str)> {
        let mut bindings = BTreeMap::new();
        for frame in &self.frames {
            for (prefix, namespace) in &frame.xml_namespaces {
                bindings.insert(prefix.as_str(), namespace.as_str());
            }
        }
        // bounded: one entry per distinct prefix bound by open elements.
        bindings.into_iter().collect()
    }
}
