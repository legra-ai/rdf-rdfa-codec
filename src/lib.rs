//! Bounded asynchronous extraction of RDFa statements from XML.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use iri_rfc3987::{Iri, IriRef};
use quick_xml::events::attributes::Attribute;
use quick_xml::events::{BytesStart, Event};
use quick_xml::name::{NamespaceResolver, ResolveResult};
use quick_xml::{NsReader, XmlVersion};
use rdf_reasoning::{
    RDF_XML_LITERAL_MAX_BYTES, RdfXmlCanonicalError,
    canonicalize_xml10_fragment_with_namespace_context,
};
use rdf_structural_model::{BlankNodeId, LanguageTag, Literal, Subject, Term, Triple};
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};

mod initial_context;
mod lists;

use lists::Lists;

const READ_AHEAD: usize = 8192;
const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";
const XHTML: &str = "http://www.w3.org/1999/xhtml";
const XHTML_VOCAB: &str = "http://www.w3.org/1999/xhtml/vocab#";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const XML_LITERAL: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral";

/// Base IRI and resource bounds for one XML document.
pub struct Config {
    base: Iri<String>,
    max_bytes: NonZeroUsize,
    max_depth: NonZeroUsize,
    max_list_entries: NonZeroUsize,
    blank_node_scope: Option<Iri<String>>,
}

impl Config {
    pub const fn new(base: Iri<String>, max_bytes: NonZeroUsize, max_depth: NonZeroUsize) -> Self {
        Self {
            base,
            max_bytes,
            max_depth,
            max_list_entries: NonZeroUsize::new(1024).unwrap(),
            blank_node_scope: None,
        }
    }
    /// Bound the number of list predicates across currently open scopes.
    #[must_use]
    pub fn with_list_limit(mut self, entries: NonZeroUsize) -> Self {
        self.max_list_entries = entries;
        self
    }

    /// Assign a distinct scope to each independently imported document.
    #[must_use]
    pub fn with_blank_node_scope(mut self, scope: Iri<String>) -> Self {
        self.blank_node_scope = Some(scope);
        self
    }
}

/// A terminal input, extraction, or sink failure.
#[derive(Debug, thiserror::Error)]
pub enum Error<E> {
    #[error("XML parsing failed: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("document exceeds the {limit}-byte input budget")]
    InputLimit { limit: usize },
    #[error("document exceeds the {limit}-element depth budget")]
    DepthLimit { limit: usize },
    #[error("active RDFa list mappings exceed the {limit}-entry budget")]
    ListLimit { limit: usize },
    #[error("unsupported RDFa construct: {0}")]
    Unsupported(&'static str),
    #[error("invalid XML+RDFa input: {0}")]
    Syntax(&'static str),
    #[error("triple consumer rejected a statement")]
    Sink(E),
    #[error("XML literal canonicalization failed: {0}")]
    XmlLiteral(#[from] RdfXmlCanonicalError),
}

#[derive(Default)]
struct Attributes {
    vocab: Option<String>,
    base: Option<String>,
    language: Option<String>,
    about: Option<String>,
    prefix: Option<String>,
    property: Option<String>,
    content: Option<String>,
    datatype: Option<String>,
    types: Option<String>,
    rel: Option<String>,
    rev: Option<String>,
    resource: Option<String>,
    href: Option<String>,
    src: Option<String>,
    namespaces: Vec<(String, String)>,
    xml_namespaces: Vec<(String, String)>,
    inlist: bool,
}

#[derive(Default)]
struct Frame {
    vocab: Option<Option<Iri<String>>>,
    base: Option<Iri<String>>,
    subject: Option<Subject>,
    explicit_subject: bool,
    resource: Option<Subject>,
    language: Option<Option<LanguageTag>>,
    prefixes: Vec<(String, String)>,
    xml_namespaces: Vec<(String, String)>,
    pending: Option<PendingLiteral>,
    incomplete: Option<IncompleteRelationships>,
    skip_element: bool,
    list_owner: usize,
}

struct IncompleteRelationships {
    inlist: bool,
    rel: Option<String>,
    rev: Option<String>,
}

struct PendingLiteral {
    properties: String,
    datatype: Option<Iri<String>>,
    content: LiteralContent,
    list_cells: Option<Vec<BlankNodeId>>,
}

enum LiteralContent {
    Text(usize),
    Xml(usize),
}

/// Read the supported XML+RDFa subset and await each triple.
///
/// The input byte bound also bounds XML token size. A bounded stack retains
/// context changes. Open text literals share one input-bounded text buffer.
/// Open XML literals share one fragment buffer bounded by the XML input cap. Lists retain bounded head/tail state and await each
/// emitted triple. The source may read ahead by one 8 KiB buffer.
/// Errors stop parsing. Earlier triples already accepted by the sink remain.
pub async fn read_xml<R, F, E>(source: R, config: &Config, mut sink: F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let limit = config.max_bytes.get();
    let source = source.take((limit as u64).saturating_add(1));
    let mut reader = NsReader::from_reader(BufReader::with_capacity(READ_AHEAD, source));
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    let mut frames = Vec::new();
    let mut lists = Lists::new(config);
    let mut buffer = Vec::new();
    let mut text = String::new();
    let mut pending_literals = 0_usize;
    let mut xml_fragment = String::new();
    let mut open_xml_literals = 0_usize;
    let mut root_seen = false;
    let mut declaration_seen = false;
    loop {
        let event = reader.read_event_into_async(&mut buffer).await;
        if reader.buffer_position() > limit as u64 || reader.get_ref().get_ref().limit() == 0 {
            return Err(Error::InputLimit { limit });
        }
        match event? {
            Event::Start(element) => {
                if frames.is_empty() && root_seen {
                    return Err(Error::Syntax("multiple document elements"));
                }
                if frames.len() == config.max_depth.get() {
                    return Err(Error::DepthLimit {
                        limit: config.max_depth.get(),
                    });
                }
                let resolver = reader.resolver();
                if matches!(
                    resolver.resolve_element(element.name()).0,
                    ResolveResult::Unknown(_)
                ) {
                    return Err(Error::Syntax("unbound element prefix"));
                }
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["<", element.as_ref(), ">"])?;
                }
                let attrs = attributes(resolver, &element)?;
                let (mut frame, property_object) =
                    frame_and_property_object(&frames, &attrs, config, reader.buffer_position())?;
                frame.xml_namespaces = attrs.xml_namespaces;
                frame.list_owner = list_owner(&frames, &frame);
                lists.open(frame.list_owner == frames.len());
                root_seen = true;
                frames.push(frame);

                let mut property = attrs.property;
                let mut explicit_literal = None;
                if property_object.is_none()
                    && let Some(properties) = property.take()
                {
                    let datatype = attrs
                        .datatype
                        .as_deref()
                        .filter(|value| !value.is_empty())
                        .map(|value| term_or_iri(value, &frames))
                        .transpose()?
                        .flatten();
                    let xml = datatype
                        .as_ref()
                        .is_some_and(|iri| iri.as_str() == XML_LITERAL);
                    match attrs.content {
                        Some(content) if !xml => {
                            explicit_literal = Some((properties, datatype, content));
                        }
                        _ => {
                            frames.last_mut().expect("current element frame").pending =
                                Some(PendingLiteral {
                                    properties,
                                    datatype,
                                    content: if xml {
                                        open_xml_literals += 1;
                                        LiteralContent::Xml(xml_fragment.len())
                                    } else {
                                        pending_literals += 1;
                                        LiteralContent::Text(text.len())
                                    },
                                    list_cells: None,
                                });
                        }
                    }
                }
                if let Some(vocabulary) = frames
                    .last()
                    .and_then(|frame| frame.vocab.as_ref())
                    .and_then(Option::as_ref)
                {
                    let base = frames
                        .iter()
                        .rev()
                        .find_map(|frame| frame.base.as_ref())
                        .unwrap_or(&config.base);
                    sink(Triple::new(
                        Subject::Iri(base.clone()),
                        parse_iri("http://www.w3.org/ns/rdfa#usesVocabulary".to_owned())?,
                        Term::Iri(vocabulary.clone()),
                    ))
                    .await
                    .map_err(Error::Sink)?;
                }
                if let Some(types) = attrs.types {
                    let frame = frames.last().expect("current element frame");
                    let subject = if !frame.explicit_subject && frame.resource.is_some() {
                        frame.resource.as_ref()
                    } else {
                        frame.subject.as_ref()
                    }
                    .ok_or(Error::Unsupported("typeof without about"))?;
                    let rdf_type = parse_iri(RDF_TYPE.to_owned())?;
                    for class in tokens(&types) {
                        let Some(class) = term_or_iri(class, &frames)? else {
                            continue;
                        };
                        sink(Triple::new(
                            subject.clone(),
                            rdf_type.clone(),
                            Term::Iri(class),
                        ))
                        .await
                        .map_err(Error::Sink)?;
                    }
                }
                let current = frames.last().expect("current element frame");
                let owner = current.list_owner;
                if let Some(resource) = &current.resource
                    && current.incomplete.is_none()
                {
                    if attrs.inlist {
                        append_list_values(
                            &frames,
                            owner,
                            attrs.rel.as_deref(),
                            &resource_term(resource.clone()),
                            &mut lists,
                            &mut sink,
                        )
                        .await?;
                    }
                    emit_relationships(
                        &frames,
                        current_subject(&frames),
                        resource,
                        attrs.rel.as_deref().filter(|_| !attrs.inlist),
                        attrs.rev.as_deref(),
                        &mut sink,
                    )
                    .await?;
                }
                if let Some(incomplete) = &current.incomplete
                    && incomplete.inlist
                {
                    for predicate in incomplete.rel.as_deref().into_iter().flat_map(tokens) {
                        if let Some(predicate) = term_or_iri(predicate, &frames)? {
                            lists.ensure(owner, predicate)?;
                        }
                    }
                }

                // Step 11 precedes completion of the inherited relationships
                // and traversal of children, even when the lexical value will
                // only become known at the closing XML event.
                let mut property_object = property_object;
                if attrs.inlist {
                    if let (Some(properties), Some(object)) =
                        (property.take(), property_object.take())
                    {
                        append_list_values(
                            &frames,
                            owner,
                            Some(&properties),
                            &resource_term(object),
                            &mut lists,
                            &mut sink,
                        )
                        .await?;
                    }
                    if let Some((properties, datatype, content)) = explicit_literal.take() {
                        let literal = literal(content, datatype, &frames)?;
                        append_list_values(
                            &frames,
                            owner,
                            Some(&properties),
                            &Term::Literal(literal),
                            &mut lists,
                            &mut sink,
                        )
                        .await?;
                    }
                    if let Some(pending) = frames
                        .last()
                        .expect("current element frame")
                        .pending
                        .as_ref()
                    {
                        let mut cells = Vec::new();
                        for predicate in tokens(&pending.properties) {
                            if let Some(predicate) = term_or_iri(predicate, &frames)? {
                                cells.push(lists.reserve(owner, predicate, &mut sink).await?);
                            }
                        }
                        frames
                            .last_mut()
                            .expect("current element frame")
                            .pending
                            .as_mut()
                            .expect("pending property")
                            .list_cells = Some(cells);
                    }
                }

                let (current, parents) = frames.split_last().expect("current element frame");
                if !current.skip_element
                    && let Some((index, parent)) = parents
                        .iter()
                        .enumerate()
                        .rev()
                        .find(|(_, frame)| !frame.skip_element)
                    && let Some(incomplete) = &parent.incomplete
                {
                    let context = &parents[..=index];
                    if incomplete.inlist {
                        // The step-10 entry belongs to the parent context,
                        // even when the child starts an independent mapping.
                        append_list_values(
                            context,
                            parent.list_owner,
                            incomplete.rel.as_deref(),
                            &resource_term(current_subject(&frames).clone()),
                            &mut lists,
                            &mut sink,
                        )
                        .await?;
                    }
                    emit_relationships(
                        context,
                        current_subject(context),
                        current_subject(&frames),
                        incomplete.rel.as_deref().filter(|_| !incomplete.inlist),
                        incomplete.rev.as_deref(),
                        &mut sink,
                    )
                    .await?;
                }
                if let (Some(properties), Some(object)) = (property, property_object) {
                    emit_property(&frames, &properties, resource_term(object), &mut sink).await?;
                }
                if let Some((properties, datatype, content)) = explicit_literal {
                    emit_literals(&frames, &properties, datatype, content, &mut sink).await?;
                }
            }
            Event::End(element) => {
                let frame = frames
                    .last_mut()
                    .ok_or(Error::Syntax("unexpected closing element"))?;
                if let Some(pending) = frame.pending.take() {
                    let content = match pending.content {
                        LiteralContent::Text(start) => {
                            let content = text[start..].to_owned();
                            pending_literals -= 1;
                            if pending_literals == 0 {
                                text.clear();
                            }
                            content
                        }
                        LiteralContent::Xml(start) => {
                            let context = xml_namespace_context(&frames);
                            let content = canonicalize_xml10_fragment_with_namespace_context(
                                &xml_fragment[start..],
                                &context,
                            )?;
                            open_xml_literals -= 1;
                            if open_xml_literals == 0 {
                                xml_fragment.clear();
                            }
                            content
                        }
                    };
                    if let Some(cells) = pending.list_cells {
                        let object = Term::Literal(literal(content, pending.datatype, &frames)?);
                        for cell in cells {
                            lists::first(cell, object.clone(), &mut sink).await?;
                        }
                    } else {
                        emit_literals(
                            &frames,
                            &pending.properties,
                            pending.datatype,
                            content,
                            &mut sink,
                        )
                        .await?;
                    }
                }
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["</", element.as_ref(), ">"])?;
                }
                lists.close(current_subject(&frames), &mut sink).await?;
                frames.pop();
            }
            Event::Text(value) => {
                check_xml(value.as_ref())?;
                if frames.is_empty() && !value.as_ref().bytes().all(xml_space) {
                    return Err(Error::Syntax("text outside document element"));
                }
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &[value.as_ref()])?;
                }
                if pending_literals > 0 {
                    text.push_str(&value.xml10_content());
                }
            }
            Event::CData(value) => {
                check_xml(value.as_ref())?;
                if frames.is_empty() {
                    return Err(Error::Syntax("CDATA outside document element"));
                }
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["<![CDATA[", value.as_ref(), "]]>"])?;
                }
                if pending_literals > 0 {
                    text.push_str(&value.xml10_content());
                }
            }
            Event::GeneralRef(reference) => {
                if frames.is_empty() {
                    return Err(Error::Syntax("entity outside document element"));
                }
                let decoded = match reference.resolve_char_ref()? {
                    Some(c) if xml_char(c) => c,
                    Some(_) => return Err(Error::Syntax("invalid XML character reference")),
                    None => match reference.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "apos" => '\'',
                        "quot" => '"',
                        _ => return Err(Error::Unsupported("custom XML entity")),
                    },
                };
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["&", reference.as_ref(), ";"])?;
                }
                if pending_literals > 0 {
                    text.push(decoded);
                }
            }
            Event::Decl(declaration) if !root_seen && !declaration_seen => {
                if declaration.version()?.as_ref() != "1.0"
                    || declaration
                        .encoding()
                        .transpose()
                        .map_err(|_| Error::Syntax("invalid XML encoding declaration"))?
                        .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("UTF-8"))
                {
                    return Err(Error::Unsupported("only UTF-8 XML 1.0"));
                }
                declaration_seen = true;
            }
            Event::Comment(text) => {
                check_xml(text.as_ref())?;
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["<!--", text.as_ref(), "-->"])?;
                }
            }
            Event::PI(text) => {
                check_xml(text.as_ref())?;
                if open_xml_literals > 0 {
                    append_xml_fragment(&mut xml_fragment, &["<?", text.as_ref(), "?>"])?;
                }
            }
            Event::DocType(_) => return Err(Error::Unsupported("DTD")),
            Event::Decl(_) | Event::Empty(_) => return Err(Error::Syntax("unexpected XML event")),
            Event::Eof if root_seen && frames.is_empty() => return Ok(()),
            Event::Eof => return Err(Error::Syntax("missing or incomplete document element")),
        }
        buffer.clear();
    }
}

fn xml_namespace_context(frames: &[Frame]) -> Vec<(&str, &str)> {
    let mut bindings = BTreeMap::new();
    for frame in frames {
        for (prefix, namespace) in &frame.xml_namespaces {
            bindings.insert(prefix.as_str(), namespace.as_str());
        }
    }
    bindings.into_iter().collect()
}

fn append_xml_fragment<E>(fragment: &mut String, pieces: &[&str]) -> Result<(), Error<E>> {
    for piece in pieces {
        if piece.len() > RDF_XML_LITERAL_MAX_BYTES - fragment.len() {
            return Err(RdfXmlCanonicalError::InputTooLarge.into());
        }
        fragment.push_str(piece);
    }
    Ok(())
}

fn attributes<E>(
    resolver: &NamespaceResolver,
    element: &BytesStart<'_>,
) -> Result<Attributes, Error<E>> {
    let mut attrs = Attributes::default();
    for attribute in element.attributes() {
        let attribute = attribute.map_err(|_| Error::Syntax("invalid XML attribute"))?;
        let value = attribute.normalized_value(XmlVersion::Explicit1_0)?;
        check_xml(&value)?;
        if let Some(binding) = attribute.key.as_namespace_binding() {
            let xml_prefix = matches!(binding, quick_xml::name::PrefixDeclaration::Named("xml"));
            if value == XMLNS || (value == XML) != xml_prefix {
                return Err(Error::Syntax("invalid reserved XML namespace binding"));
            }
            let xml_name = match binding {
                quick_xml::name::PrefixDeclaration::Default => "",
                quick_xml::name::PrefixDeclaration::Named(prefix) => prefix,
            };
            attrs
                .xml_namespaces
                .push((xml_name.to_owned(), value.to_string()));
            if let quick_xml::name::PrefixDeclaration::Named(prefix) = binding
                && prefix != "_"
            {
                IriRef::parse(value.as_ref())
                    .map_err(|_| Error::Syntax("invalid namespace IRI"))?;
                attrs
                    .namespaces
                    .push((prefix.to_lowercase(), value.into_owned()));
            }
            continue;
        }
        let (namespace, local) = resolver.resolve_attribute(attribute.key);
        let namespace = match namespace {
            ResolveResult::Unknown(_) => return Err(Error::Syntax("unbound attribute prefix")),
            ResolveResult::Unbound => None,
            ResolveResult::Bound(namespace) => {
                // The resolver stores the lexical spelling of the binding.
                let binding = Attribute {
                    key: attribute.key,
                    value: Cow::Borrowed(namespace.0),
                };
                Some(binding.normalized_value(XmlVersion::Explicit1_0)?)
            }
        };
        let destination = match namespace.as_deref() {
            Some(XML) => match local.as_ref() {
                "base" => &mut attrs.base,
                "lang" => &mut attrs.language,
                _ => continue,
            },
            Some(namespace) if namespace != XHTML => continue,
            _ => match local.as_ref() {
                "about" => &mut attrs.about,
                "prefix" => &mut attrs.prefix,
                "property" => &mut attrs.property,
                "content" => &mut attrs.content,
                "datatype" => &mut attrs.datatype,
                "rel" => &mut attrs.rel,
                "rev" => &mut attrs.rev,
                "typeof" => &mut attrs.types,
                "vocab" => &mut attrs.vocab,
                "inlist" => {
                    if attrs.inlist {
                        return Err(Error::Syntax("duplicate RDFa attribute"));
                    }
                    attrs.inlist = true;
                    continue;
                }
                "resource" => &mut attrs.resource,
                "href" => &mut attrs.href,
                "src" => &mut attrs.src,
                _ => continue,
            },
        };
        if destination.replace(value.into_owned()).is_some() {
            return Err(Error::Syntax("duplicate RDFa attribute"));
        }
    }
    Ok(attrs)
}

fn frame_and_property_object<E>(
    parents: &[Frame],
    attrs: &Attributes,
    config: &Config,
    element_end: u64,
) -> Result<(Frame, Option<Subject>), Error<E>> {
    let inherited_base = parents
        .iter()
        .rev()
        .find_map(|frame| frame.base.as_ref())
        .unwrap_or(&config.base);
    let base = attrs
        .base
        .as_deref()
        .map(|value| resolve(value, inherited_base))
        .transpose()?;
    let active_base = base.as_ref().unwrap_or(inherited_base);
    let mut frame = Frame {
        vocab: attrs
            .vocab
            .as_deref()
            .map(|value| {
                if value.is_empty() {
                    Ok(None)
                } else {
                    resolve(value, active_base).map(Some)
                }
            })
            .transpose()?,
        language: attrs
            .language
            .as_ref()
            .map(|tag| {
                if tag.is_empty() {
                    Ok(None)
                } else {
                    LanguageTag::try_new(tag.clone())
                        .map(Some)
                        .map_err(|_| Error::Syntax("invalid xml:lang"))
                }
            })
            .transpose()?,
        prefixes: attrs.namespaces.clone(),
        ..Frame::default()
    };
    if let Some(prefixes) = attrs.prefix.as_deref() {
        let mut pairs = tokens(prefixes);
        while let Some(prefix) = pairs.next() {
            let name = prefix
                .strip_suffix(':')
                .filter(|name| name.is_empty() || xsd_datatypes::Xml11Name::ncname(name))
                .ok_or(Error::Syntax("invalid RDFa prefix name"))?;
            let iri = pairs
                .next()
                .ok_or(Error::Syntax("missing RDFa prefix IRI"))?;
            if !name.is_empty() && name != "_" {
                IriRef::parse(iri).map_err(|_| Error::Syntax("invalid RDFa prefix IRI"))?;
                frame.prefixes.push((name.to_lowercase(), iri.to_owned()));
            }
        }
    }
    if let Some(value) = attrs.about.as_deref() {
        frame.subject = resource(value, active_base, &frame, parents, config)?;
    }
    frame.explicit_subject = frame.subject.is_some();
    if !frame.explicit_subject && parents.is_empty() {
        frame.subject = Some(Subject::Iri(resolve("", active_base)?));
    }
    let related = attrs.rel.is_some() || attrs.rev.is_some();
    let iri_property =
        attrs.property.is_some() && attrs.content.is_none() && attrs.datatype.is_none();
    let mut endpoint = None;
    if related || iri_property || !frame.explicit_subject {
        if let Some(value) = attrs.resource.as_deref() {
            endpoint = resource(value, active_base, &frame, parents, config)?;
        }
        if endpoint.is_none()
            && let Some(value) = attrs.href.as_deref().or(attrs.src.as_deref())
        {
            endpoint = Some(Subject::Iri(resolve(value, active_base)?));
        }
    }
    let mut property_object = None;
    let typed_without_about = attrs.types.is_some() && !frame.explicit_subject;
    let anonymous = || anonymous_resource(config, element_end);
    if related {
        let object = match endpoint {
            Some(endpoint) => endpoint,
            None if typed_without_about => anonymous()?,
            None => {
                frame.incomplete = Some(IncompleteRelationships {
                    inlist: attrs.inlist,
                    rel: attrs.rel.clone(),
                    rev: attrs.rev.clone(),
                });
                anonymous()?
            }
        };
        if typed_without_about && iri_property && attrs.about.is_none() {
            property_object = Some(object.clone());
        }
        frame.resource = Some(object);
    } else if let Some(endpoint) = endpoint {
        if iri_property {
            if typed_without_about && !parents.is_empty() {
                frame.resource = Some(endpoint.clone());
            }
            property_object = Some(endpoint);
        } else {
            frame.subject = Some(endpoint);
        }
    } else if typed_without_about {
        if iri_property {
            let object = match frame.subject.as_ref() {
                Some(subject) => subject.clone(),
                None => {
                    let blank = anonymous()?;
                    frame.resource = Some(blank.clone());
                    blank
                }
            };
            if attrs.about.is_none() {
                property_object = Some(object);
            }
        } else if frame.subject.is_none() {
            frame.subject = Some(anonymous()?);
        }
    }
    frame.skip_element =
        frame.subject.is_none() && frame.resource.is_none() && attrs.property.is_none();
    frame.base = base.or_else(|| parents.is_empty().then(|| config.base.clone()));
    Ok((frame, property_object))
}

fn anonymous_resource<E>(config: &Config, element_end: u64) -> Result<Subject, Error<E>> {
    let scope = config.blank_node_scope.as_ref().ok_or(Error::Unsupported(
        "anonymous resource requires a document scope",
    ))?;
    // Start events end at distinct offsets. A space is illegal in an explicit
    // CURIE reference, so these labels cannot alias labels declared in the input.
    let blank = BlankNodeId::try_new(scope.clone(), format!("generated {element_end}"))
        .expect("generated labels are nonempty");
    Ok(Subject::BlankNode(blank))
}

fn resource<E>(
    value: &str,
    base: &Iri<String>,
    frame: &Frame,
    parents: &[Frame],
    config: &Config,
) -> Result<Option<Subject>, Error<E>> {
    let identifier = value.trim_matches(|c: char| c.is_ascii() && xml_space(c as u8));
    let bracketed = identifier.starts_with('[');
    let curie = if bracketed {
        identifier[1..]
            .strip_suffix(']')
            .ok_or(Error::Syntax("unclosed RDFa safe CURIE"))?
    } else {
        identifier
    };
    if let Some(label) = curie.strip_prefix("_:") {
        if label.starts_with("//") || IriRef::parse(label).is_err() {
            if bracketed {
                return Ok(None);
            }
            return Err(Error::Syntax("invalid blank-node CURIE reference"));
        }
        let scope = config.blank_node_scope.as_ref().ok_or(Error::Unsupported(
            "blank-node CURIE requires a document scope",
        ))?;
        // The empty reference names one document-level node. Its internal
        // label cannot be spelled by a labelled blank CURIE.
        let label = if label.is_empty() {
            "empty reference"
        } else {
            label
        };
        return BlankNodeId::try_new(scope.clone(), label.to_owned())
            .map(|blank| Some(Subject::BlankNode(blank)))
            .map_err(|_| Error::Syntax("invalid blank-node CURIE reference"));
    }
    match expanded(curie, std::iter::once(frame).chain(parents.iter().rev())) {
        Some(value) if bracketed => Ok(expanded_iri::<E>(value, base).ok().map(Subject::Iri)),
        Some(value) => expanded_iri(value, base).map(|iri| Some(Subject::Iri(iri))),
        None if bracketed => Ok(None),
        None => resolve(identifier, base).map(|iri| Some(Subject::Iri(iri))),
    }
}

fn resource_term(resource: Subject) -> Term {
    match resource {
        Subject::Iri(iri) => Term::Iri(iri),
        Subject::BlankNode(blank) => Term::BlankNode(blank),
        Subject::Extension(never) => match never {},
    }
}

fn current_subject(frames: &[Frame]) -> &Subject {
    let (current, parents) = frames
        .split_last()
        .expect("a statement belongs to an element");
    current
        .subject
        .as_ref()
        .or_else(|| {
            parents
                .iter()
                .rev()
                .find_map(|frame| frame.resource.as_ref().or(frame.subject.as_ref()))
        })
        .expect("document frame establishes an RDFa subject")
}

fn list_owner(parents: &[Frame], frame: &Frame) -> usize {
    let Some(parent) = parents.last() else {
        return 0;
    };
    if frame.skip_element {
        return parent.list_owner;
    }
    let parent_object = parents
        .iter()
        .rev()
        .find_map(|parent| parent.resource.as_ref().or(parent.subject.as_ref()));
    let subject = frame.subject.as_ref().or(parent_object);
    let inherited_subject = current_subject(&parents[..=parent.list_owner]);
    // A changed new subject creates a new mapping. A subject inherited from
    // a relationship object also needs a fresh mapping if the old map belongs
    // to a different subject (test-suite case 0226).
    if subject.is_some_and(|subject| Some(subject) != parent_object || subject != inherited_subject)
    {
        parents.len()
    } else {
        parent.list_owner
    }
}

async fn append_list_values<F, E>(
    frames: &[Frame],
    owner: usize,
    predicates: Option<&str>,
    object: &Term,
    lists: &mut Lists<'_>,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    for predicate in predicates.into_iter().flat_map(tokens) {
        if let Some(predicate) = term_or_iri(predicate, frames)? {
            lists.append(owner, predicate, object.clone(), sink).await?;
        }
    }
    Ok(())
}

async fn emit_relationships<F, E>(
    context: &[Frame],
    subject: &Subject,
    resource: &Subject,
    rel: Option<&str>,
    rev: Option<&str>,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    for (source, predicates, target) in [(subject, rel, resource), (resource, rev, subject)] {
        for predicate in predicates.into_iter().flat_map(tokens) {
            let Some(predicate) = term_or_iri(predicate, context)? else {
                continue;
            };
            sink(Triple::new(
                source.clone(),
                predicate,
                resource_term(target.clone()),
            ))
            .await
            .map_err(Error::Sink)?;
        }
    }
    Ok(())
}

async fn emit_literals<F, E>(
    frames: &[Frame],
    properties: &str,
    datatype: Option<Iri<String>>,
    content: String,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let object = Term::Literal(literal(content, datatype, frames)?);
    emit_property(frames, properties, object, sink).await
}

async fn emit_property<F, E>(
    frames: &[Frame],
    properties: &str,
    object: Term,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let subject = current_subject(frames);
    for predicate in tokens(properties) {
        let Some(predicate) = term_or_iri(predicate, frames)? else {
            continue;
        };
        sink(Triple::new(subject.clone(), predicate, object.clone()))
            .await
            .map_err(Error::Sink)?;
    }
    Ok(())
}

fn literal<E>(
    content: String,
    datatype: Option<Iri<String>>,
    frames: &[Frame],
) -> Result<Literal, Error<E>> {
    if let Some(iri) = datatype {
        return Literal::typed(content, iri).map_err(|_| Error::Syntax("invalid literal metadata"));
    }
    let language = frames
        .iter()
        .rev()
        .find_map(|frame| frame.language.as_ref());
    Ok(match language {
        Some(Some(tag)) => Literal::language_tagged(content, tag.clone()),
        _ => Literal::string(content),
    })
}

fn term_or_iri<E>(token: &str, frames: &[Frame]) -> Result<Option<Iri<String>>, Error<E>> {
    if token.starts_with("_:") || token.starts_with('[') {
        return Ok(None);
    }
    let mut characters = token.chars();
    if characters
        .next()
        .is_some_and(xsd_datatypes::Xml11Name::name_start)
        && characters.all(|ch| ch == '/' || xsd_datatypes::Xml11Name::name_char(ch))
    {
        if let Some(Some(vocabulary)) = frames.iter().rev().find_map(|frame| frame.vocab.as_ref()) {
            return parse_iri(format!("{vocabulary}{token}")).map(Some);
        }
        return initial_context::term(token)
            .map(|iri| parse_iri(iri.to_owned()))
            .transpose();
    }
    if let Some(value) = expanded(token, frames.iter().rev()) {
        let base = frames
            .iter()
            .rev()
            .find_map(|frame| frame.base.as_ref())
            .expect("the root frame has a base");
        return expanded_iri(value, base).map(Some);
    }
    parse_iri(token.to_owned()).map(Some)
}

fn expanded<'a>(token: &str, frames: impl Iterator<Item = &'a Frame>) -> Option<String> {
    let (prefix, reference) = token.split_once(':')?;
    if reference.starts_with("//") {
        return None;
    }
    let namespace = if prefix.is_empty() {
        XHTML_VOCAB
    } else {
        let prefix = prefix.to_lowercase();
        frames
            .flat_map(|frame| frame.prefixes.iter().rev())
            .find_map(|(key, value)| (key == &prefix).then_some(value.as_str()))
            .or_else(|| initial_context::prefix(&prefix))?
    };
    Some(format!("{namespace}{reference}"))
}

fn expanded_iri<E>(value: String, base: &Iri<String>) -> Result<Iri<String>, Error<E>> {
    match Iri::parse_owned(value) {
        Ok(iri) => Ok(iri),
        Err((_, reference)) => resolve(&reference, base),
    }
}

fn parse_iri<E>(value: String) -> Result<Iri<String>, Error<E>> {
    Iri::parse_owned(value).map_err(|_| Error::Syntax("invalid RDF IRI"))
}

fn resolve<E>(reference: &str, base: &Iri<String>) -> Result<Iri<String>, Error<E>> {
    IriRef::parse(reference)
        .map_err(|_| Error::Syntax("invalid IRI reference"))?
        .resolve_against(base)
        .map_err(|_| Error::Syntax("invalid relative IRI"))
}

fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_ascii() && xml_space(c as u8))
        .filter(|token| !token.is_empty())
}

fn xml_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\r' | b'\n' | b'\t')
}

fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

fn check_xml<E>(text: &str) -> Result<(), Error<E>> {
    if text.chars().all(xml_char) {
        Ok(())
    } else {
        Err(Error::Syntax("invalid XML character"))
    }
}
