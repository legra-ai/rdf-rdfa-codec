//! RDFa processing steps that run when an element opens.

use quick_xml::events::BytesStart;
use quick_xml::name::{NamespaceResolver, ResolveResult};
use rdf_structural_model::{DatatypeOrigin, Subject, Term, Triple};

use crate::Error;
use crate::attributes::Attributes;
use crate::datetime::TimeDatatype;
use crate::emit::{append_list_values, emit_literals, emit_property, emit_relationships};
use crate::expansion::Expansion;
use crate::frame::{
    Frame, LiteralContent, PendingLiteral, current_subject, frame_and_property_object, list_owner,
};
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::statement::{Datatype, Statement};
use crate::terms::{literal, parse_iri, term_or_iri, tokens};
use crate::weight::Weight;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const XML_LITERAL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral";
const USES_VOCABULARY: &str = "http://www.w3.org/ns/rdfa#usesVocabulary";

impl Processor {
    /// Open an element whose start tag ends at `position`.
    pub(crate) fn start(
        &mut self,
        resolver: &NamespaceResolver,
        element: &BytesStart<'_>,
        position: u64,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        self.check_depth()?;
        if matches!(
            resolver.resolve_element(element.name()).0,
            ResolveResult::Unknown(_)
        ) {
            return Err(Error::Syntax("unbound element prefix"));
        }
        if self.open_xml_literals > 0 {
            self.capture(&["<", element.as_ref(), ">"])?;
        }
        let attrs = Attributes::read(self.host, resolver, element)?;
        self.open(attrs, position, out)
    }

    /// Fail when one more open element would pass the depth limit.
    pub(crate) fn check_depth(&self) -> Result<(), Error> {
        if self.frames.len() == self.config.max_depth.get() {
            return Err(Error::DepthLimit {
                limit: self.config.max_depth.get(),
            });
        }
        Ok(())
    }

    /// Whether markup is being captured for an open XML literal.
    pub(crate) fn captures_xml(&self) -> bool {
        self.open_xml_literals > 0
    }

    /// Open an element with `attrs`, whose start ends at `position`.
    pub(crate) fn open(
        &mut self,
        attrs: Attributes,
        position: u64,
        out: &mut Outbox,
    ) -> Result<(), Error> {
        out.json_ld_script = attrs.is_json_ld_script();
        let host = self.host;
        let (mut frame, property_object) = frame_and_property_object(
            &self.frames,
            &attrs,
            &self.config,
            &self.initial,
            self.declared.as_mut(),
            position,
        )?;
        frame.xml_namespaces = attrs.xml_namespaces;
        frame.list_owner = list_owner(&self.frames, &frame);
        self.lists.open(frame.list_owner == self.frames.len());
        self.frames.push(frame);
        let opened = self.current();
        if !opened.skip_element {
            // Its subject is compared and copied, also without a statement.
            out.expansion
                .charge(current_subject(&self.frames).weight())?;
        }

        let mut property = attrs.property;
        let mut explicit_literal = None;
        if property_object.is_none()
            && let Some(properties) = property.take()
        {
            let datatype = attrs
                .datatype
                .as_deref()
                .filter(|value| !value.is_empty())
                .map(|value| term_or_iri(value, &self.frames, host))
                .transpose()?
                .flatten()
                .map(|iri| Datatype {
                    iri,
                    origin: DatatypeOrigin::Written,
                });
            let xml = datatype
                .as_ref()
                .is_some_and(|datatype| datatype.iri.as_str() == XML_LITERAL);
            match attrs.content {
                Some(content) if !xml => {
                    let datatype = if attrs.time_datatype {
                        TimeDatatype::implied(&content)
                    } else {
                        datatype
                    };
                    explicit_literal = Some((properties, datatype, content));
                }
                _ => {
                    let content = if xml {
                        self.open_xml_literals += 1;
                        LiteralContent::Xml(self.xml_fragment.len())
                    } else {
                        self.pending_literals += 1;
                        LiteralContent::Text(self.text.len())
                    };
                    self.current_mut().pending = Some(PendingLiteral {
                        properties,
                        datatype,
                        time_datatype: attrs.time_datatype,
                        content,
                        list_cells: None,
                    });
                }
            }
        }
        self.emit_vocabulary(out)?;
        if let Some(types) = attrs.types {
            self.emit_types(&types, out)?;
        }
        let frames = &self.frames;
        let current = frames.last().expect("current element frame");
        let owner = current.list_owner;
        if let Some(resource) = &current.resource
            && current.incomplete.is_none()
        {
            if attrs.inlist {
                append_list_values(
                    frames,
                    owner,
                    attrs.rel.as_deref(),
                    || resource.object(),
                    &mut self.lists,
                    host,
                    out,
                )?;
            }
            emit_relationships(
                frames,
                current_subject(frames),
                resource,
                attrs.rel.as_deref().filter(|_| !attrs.inlist),
                attrs.rev.as_deref(),
                host,
                out,
            )?;
        }
        if let Some(incomplete) = &current.incomplete
            && incomplete.inlist
        {
            for predicate in incomplete.rel.as_deref().into_iter().flat_map(tokens) {
                if let Some(predicate) = term_or_iri(predicate, frames, host)? {
                    self.lists.ensure(owner, predicate)?;
                }
            }
        }

        // Step 11 precedes completion of the inherited relationships and
        // traversal of children, even when the lexical value will only become
        // known at the closing XML event.
        let mut property_object = property_object;
        if attrs.inlist {
            if let (Some(properties), Some(object)) = (property.take(), property_object.take()) {
                append_list_values(
                    frames,
                    owner,
                    Some(&properties),
                    || object.object(),
                    &mut self.lists,
                    host,
                    out,
                )?;
            }
            if let Some((properties, datatype, content)) = explicit_literal.take() {
                let literal = literal(content, datatype, frames)?;
                append_list_values(
                    frames,
                    owner,
                    Some(&properties),
                    || Ok(literal.clone()),
                    &mut self.lists,
                    host,
                    out,
                )?;
            }
            self.reserve_list_cells(owner, out)?;
        }
        self.complete_parent_relationships(out)?;
        if let (Some(properties), Some(object)) = (property, property_object) {
            emit_property(&self.frames, &properties, || object.object(), host, out)?;
        }
        if let Some((properties, datatype, content)) = explicit_literal {
            emit_literals(&self.frames, &properties, datatype, content, host, out)?;
        }
        Ok(())
    }

    fn emit_vocabulary(&self, out: &mut Outbox) -> Result<(), Error> {
        let Some(vocabulary) = self
            .frames
            .last()
            .and_then(|frame| frame.vocab.as_ref())
            .and_then(Option::as_ref)
        else {
            return Ok(());
        };
        let base = self
            .frames
            .iter()
            .rev()
            .find_map(|frame| frame.base.as_ref())
            .unwrap_or(&self.config.base);
        out.push(Statement::resource(Triple::new(
            Subject::Iri(base.iri()?),
            parse_iri(USES_VOCABULARY.to_owned())?,
            Term::Iri(vocabulary.clone()),
        )))?;
        Ok(())
    }

    fn emit_types(&self, types: &str, out: &mut Outbox) -> Result<(), Error> {
        let frame = self.frames.last().expect("current element frame");
        let subject = if !frame.explicit_subject && frame.resource.is_some() {
            frame.resource.as_ref()
        } else {
            frame.subject.as_ref()
        }
        .ok_or(Error::Unsupported("typeof without about"))?;
        let rdf_type = parse_iri(RDF_TYPE.to_owned())?;
        for class in tokens(types) {
            let Some(class) = term_or_iri(class, &self.frames, self.host)? else {
                continue;
            };
            out.push(Statement::resource(Triple::new(
                subject.subject()?,
                rdf_type.clone(),
                Term::Iri(class),
            )))?;
        }
        Ok(())
    }

    fn reserve_list_cells(&mut self, owner: usize, out: &mut Outbox) -> Result<(), Error> {
        let Some(properties) = self
            .current()
            .pending
            .as_ref()
            .map(|p| p.properties.clone())
        else {
            return Ok(());
        };
        let mut cells = Vec::new();
        for predicate in tokens(&properties) {
            if let Some(predicate) = term_or_iri(predicate, &self.frames, self.host)? {
                cells.push(self.lists.reserve(owner, predicate, out)?);
            }
        }
        self.current_mut()
            .pending
            .as_mut()
            .expect("pending property")
            .list_cells = Some(cells);
        Ok(())
    }

    fn complete_parent_relationships(&mut self, out: &mut Outbox) -> Result<(), Error> {
        let frames = &self.frames;
        let (current, parents) = frames.split_last().expect("current element frame");
        if current.skip_element {
            return Ok(());
        }
        let Some((index, parent)) = parents
            .iter()
            .enumerate()
            .rev()
            .find(|(_, frame)| !frame.skip_element)
        else {
            return Ok(());
        };
        let Some(incomplete) = &parent.incomplete else {
            return Ok(());
        };
        // Every child reads the predicates again, also without a statement.
        let predicates = [&incomplete.rel, &incomplete.rev];
        let predicates: usize = predicates.into_iter().flatten().map(String::len).sum();
        out.expansion.charge(predicates * Expansion::READ_AGAIN)?;
        let context = &parents[..=index];
        if incomplete.inlist {
            // The step-10 entry belongs to the parent context, even when the
            // child starts an independent mapping.
            append_list_values(
                context,
                parent.list_owner,
                incomplete.rel.as_deref(),
                || current_subject(frames).object(),
                &mut self.lists,
                self.host,
                out,
            )?;
        }
        emit_relationships(
            context,
            current_subject(context),
            current_subject(frames),
            incomplete.rel.as_deref().filter(|_| !incomplete.inlist),
            incomplete.rev.as_deref(),
            self.host,
            out,
        )
    }

    fn current(&self) -> &Frame {
        self.frames.last().expect("current element frame")
    }

    fn current_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("current element frame")
    }
}
