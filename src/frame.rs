//! Evaluation context of one element and its subject selection.

use iri_namespace::{NameSyntax, PrefixLabel};
use iri_rfc3987::{Iri, IriRef};
use rdf_structural_model::{BlankNodeId, LanguageTag, Subject};

use crate::attributes::Attributes;
use crate::base::Base;
use crate::curie::{CurieScope, InitialContext};
use crate::declared::DeclaredPrefixes;
use crate::resource::Resource;
use crate::statement::Datatype;
use crate::terms::{check_declared, tokens, xml_space};
use crate::{Config, Error};

#[derive(Default)]
pub(crate) struct Frame {
    pub(crate) vocab: Option<Option<Iri<String>>>,
    pub(crate) base: Option<Base>,
    /// Base for relative IRIs produced by prefix expansion, when it differs.
    pub(crate) prefix_base: Option<Base>,
    pub(crate) subject: Option<Resource>,
    pub(crate) explicit_subject: bool,
    pub(crate) resource: Option<Resource>,
    pub(crate) language: Option<Option<LanguageTag>>,
    /// The prefix mappings this element declares.
    pub(crate) curie_scope: Option<Box<CurieScope>>,
    /// The outermost prefix mappings, held by the document frame.
    pub(crate) initial: Option<InitialContext>,
    pub(crate) xml_namespaces: Vec<(String, String)>,
    pub(crate) pending: Option<PendingLiteral>,
    pub(crate) incomplete: Option<IncompleteRelationships>,
    pub(crate) skip_element: bool,
    pub(crate) list_owner: usize,
}

pub(crate) struct IncompleteRelationships {
    pub(crate) inlist: bool,
    pub(crate) rel: Option<String>,
    pub(crate) rev: Option<String>,
}

pub(crate) struct PendingLiteral {
    pub(crate) properties: String,
    pub(crate) datatype: Option<Datatype>,
    pub(crate) time_datatype: bool,
    pub(crate) content: LiteralContent,
    pub(crate) list_cells: Option<Vec<BlankNodeId>>,
}

pub(crate) enum LiteralContent {
    Text(usize),
    Xml(usize),
}

pub(crate) fn frame_and_property_object(
    parents: &[Frame],
    attrs: &Attributes,
    config: &Config,
    initial: &InitialContext,
    declared: Option<&mut DeclaredPrefixes>,
    element_end: u64,
) -> Result<(Frame, Option<Resource>), Error> {
    let inherited_base = parents
        .iter()
        .rev()
        .find_map(|frame| frame.base.as_ref())
        .unwrap_or(&config.base);
    let base = attrs
        .base
        .as_deref()
        .map(|value| inherited_base.join(value))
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
                    active_base.resolve_declared(value).map(Some)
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
        ..Frame::default()
    };
    // bounded: the prefix declarations of one element.
    let mut declarations = attrs.namespaces.clone();
    if let Some(prefixes) = attrs.prefix.as_deref() {
        let mut pairs = tokens(prefixes);
        while let Some(prefix) = pairs.next() {
            let label = prefix
                .strip_suffix(':')
                .and_then(|name| PrefixLabel::try_new(name.to_lowercase()).ok())
                .ok_or(Error::Syntax("invalid RDFa prefix name"))?;
            let iri = pairs
                .next()
                .ok_or(Error::Syntax("missing RDFa prefix IRI"))?;
            if NameSyntax::Rdfa.accepts_prefix(&label) && !label.is_default() {
                if declarations.len() == config.max_prefixes.get() {
                    return Err(Error::PrefixLimit {
                        limit: config.max_prefixes.get(),
                    });
                }
                let iri = IriRef::parse_owned(iri.to_owned())
                    .map_err(|_| Error::Syntax("invalid RDFa prefix IRI"))?;
                declarations.push((label, iri));
            }
        }
    }
    for (_, namespace) in &declarations {
        check_declared(namespace.as_str())?;
    }
    if let Some(declared) = declared {
        declared.record(&declarations)?;
    }
    frame.curie_scope = CurieScope::declare(
        parents.iter().rev(),
        declarations,
        config.max_prefixes.get(),
    )?
    .map(Box::new);
    frame.initial = parents.is_empty().then(|| initial.clone());
    if let Some(value) = attrs.about.as_deref() {
        frame.subject = resource(value, active_base, &frame, parents, config)?;
    }
    frame.explicit_subject = frame.subject.is_some();
    if !frame.explicit_subject && parents.is_empty() {
        frame.subject = Some(Resource::resolve("", active_base)?);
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
            endpoint = Some(Resource::resolve(value, active_base)?);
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
    if parents.is_empty() {
        frame.prefix_base = config.location.clone();
    }
    Ok((frame, property_object))
}

pub(crate) fn anonymous_resource(config: &Config, element_end: u64) -> Result<Resource, Error> {
    let scope = config.blank_node_scope.as_ref().ok_or(Error::Unsupported(
        "anonymous resource requires a document scope",
    ))?;
    // Start events end at distinct offsets. A space is illegal in an explicit
    // CURIE reference, so these labels cannot alias labels declared in the input.
    let blank = BlankNodeId::try_new(scope.clone(), format!("generated {element_end}"))
        .expect("generated labels are nonempty");
    Ok(Resource::Known(Subject::BlankNode(blank)))
}

pub(crate) fn resource(
    value: &str,
    base: &Base,
    frame: &Frame,
    parents: &[Frame],
    config: &Config,
) -> Result<Option<Resource>, Error> {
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
            .map(|blank| Some(Resource::Known(Subject::BlankNode(blank))))
            .map_err(|_| Error::Syntax("invalid blank-node CURIE reference"));
    }
    let scopes = std::iter::once(frame).chain(parents.iter().rev());
    let syntax = if bracketed {
        NameSyntax::RdfaSafeCurie
    } else {
        NameSyntax::Rdfa
    };
    match CurieScope::expand(scopes, identifier, syntax, base) {
        Ok(Some(iri)) => Ok(Some(Resource::Known(Subject::Iri(iri)))),
        // The prefix stands for a relative IRI.
        Err(Error::RelativeIri { reference }) => Ok(Some(Resource::Relative(reference))),
        Ok(None) | Err(_) if bracketed => Ok(None),
        Ok(None) => Resource::resolve(identifier, base).map(Some),
        Err(error) => Err(error),
    }
}

pub(crate) fn current_subject(frames: &[Frame]) -> &Resource {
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

pub(crate) fn list_owner(parents: &[Frame], frame: &Frame) -> usize {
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
