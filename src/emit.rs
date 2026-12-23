//! Statement emission for relationships, properties and lists.

use rdf_structural_model::{Subject, Term, Triple};

use iri_rfc3987::Iri;

use crate::Error;
use crate::frame::{Frame, current_subject};
use crate::host::Host;
use crate::lists::Lists;
use crate::outbox::Outbox;
use crate::terms::{literal, resource_term, term_or_iri, tokens};

pub(crate) fn append_list_values(
    frames: &[Frame],
    owner: usize,
    predicates: Option<&str>,
    object: &Term,
    lists: &mut Lists,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    for predicate in predicates.into_iter().flat_map(tokens) {
        if let Some(predicate) = term_or_iri(predicate, frames, host)? {
            lists.append(owner, predicate, object.clone(), out)?;
        }
    }
    Ok(())
}

pub(crate) fn emit_relationships(
    context: &[Frame],
    subject: &Subject,
    resource: &Subject,
    rel: Option<&str>,
    rev: Option<&str>,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    for (source, predicates, target) in [(subject, rel, resource), (resource, rev, subject)] {
        for predicate in predicates.into_iter().flat_map(tokens) {
            let Some(predicate) = term_or_iri(predicate, context, host)? else {
                continue;
            };
            out.push(Triple::new(
                source.clone(),
                predicate,
                resource_term(target.clone()),
            ))?;
        }
    }
    Ok(())
}

pub(crate) fn emit_literals(
    frames: &[Frame],
    properties: &str,
    datatype: Option<Iri<String>>,
    content: String,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    let object = Term::Literal(literal(content, datatype, frames)?);
    emit_property(frames, properties, object, host, out)
}

pub(crate) fn emit_property(
    frames: &[Frame],
    properties: &str,
    object: Term,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    let subject = current_subject(frames);
    for predicate in tokens(properties) {
        let Some(predicate) = term_or_iri(predicate, frames, host)? else {
            continue;
        };
        out.push(Triple::new(subject.clone(), predicate, object.clone()))?;
    }
    Ok(())
}
