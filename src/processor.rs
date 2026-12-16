//! Bounded RDFa evaluation state for one document.

use std::collections::BTreeMap;

use rdf_reasoning::{
    RDF_XML_LITERAL_MAX_BYTES, RdfXmlCanonicalError,
    canonicalize_xml10_fragment_with_namespace_context,
};
use rdf_structural_model::{Term, Triple};

use crate::datetime::TimeDatatype;
use crate::emit::emit_literals;
use crate::frame::{Frame, LiteralContent, current_subject};
use crate::host::Host;
use crate::lists::{self, Lists};
use crate::terms::literal;
use crate::{Config, Error};

/// Open element frames, list mappings and literal capture buffers.
///
/// Open text literals share one buffer and open XML literals share one
/// fragment buffer; both are bounded by the document byte limit and the
/// XML literal limit respectively.
pub(crate) struct Processor<'c> {
    pub(crate) config: &'c Config,
    pub(crate) host: Host,
    pub(crate) frames: Vec<Frame>,
    pub(crate) lists: Lists<'c>,
    pub(crate) text: String,
    pub(crate) pending_literals: usize,
    pub(crate) xml_fragment: String,
    pub(crate) open_xml_literals: usize,
}

impl<'c> Processor<'c> {
    pub(crate) fn new(config: &'c Config, host: Host) -> Self {
        Self {
            config,
            host,
            frames: Vec::new(),
            lists: Lists::new(config),
            text: String::new(),
            pending_literals: 0,
            xml_fragment: String::new(),
            open_xml_literals: 0,
        }
    }

    /// Whether no element is open.
    pub(crate) fn is_outside_root(&self) -> bool {
        self.frames.is_empty()
    }

    /// Record character data with its markup spelling and decoded value.
    pub(crate) fn characters<E>(&mut self, markup: &[&str], decoded: &str) -> Result<(), Error<E>> {
        if self.open_xml_literals > 0 {
            self.capture(markup)?;
        }
        if self.pending_literals > 0 {
            self.text.push_str(decoded);
        }
        Ok(())
    }

    /// Append markup to the open XML literals.
    pub(crate) fn capture<E>(&mut self, pieces: &[&str]) -> Result<(), Error<E>> {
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
    pub(crate) async fn end<F, E>(&mut self, name: &str, sink: &mut F) -> Result<(), Error<E>>
    where
        F: AsyncFnMut(Triple) -> Result<(), E>,
    {
        let frame = self
            .frames
            .last_mut()
            .ok_or(Error::Syntax("unexpected closing element"))?;
        if let Some(pending) = frame.pending.take() {
            let content = match pending.content {
                LiteralContent::Text(start) => {
                    let content = self.text[start..].to_owned();
                    self.pending_literals -= 1;
                    if self.pending_literals == 0 {
                        self.text.clear();
                    }
                    content
                }
                LiteralContent::Xml(start) => {
                    let context = self.xml_namespace_context();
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
                TimeDatatype::of(&content).map(TimeDatatype::iri)
            } else {
                pending.datatype
            };
            if let Some(cells) = pending.list_cells {
                let object = Term::Literal(literal(content, datatype, &self.frames)?);
                for cell in cells {
                    lists::first(cell, object.clone(), sink).await?;
                }
            } else {
                emit_literals(
                    &self.frames,
                    &pending.properties,
                    datatype,
                    content,
                    self.host,
                    sink,
                )
                .await?;
            }
        }
        self.capture(&["</", name, ">"])?;
        self.lists
            .close(current_subject(&self.frames), sink)
            .await?;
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
