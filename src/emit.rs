//! Statement emission for relationships, properties and lists.

use crate::Error;
use crate::frame::{Frame, current_subject};
use crate::host::Host;
use crate::lists::Lists;
use crate::outbox::Outbox;
use crate::resource::Resource;
use crate::statement::{Datatype, Object};
use crate::terms::{literal, term_or_iri, tokens};

pub(crate) fn append_list_values(
    frames: &[Frame],
    owner: usize,
    predicates: Option<&str>,
    object: impl Fn() -> Result<Object, Error>,
    lists: &mut Lists,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    for predicate in predicates.into_iter().flat_map(tokens) {
        if let Some(predicate) = term_or_iri(predicate, frames, host)? {
            lists.append(owner, predicate, object()?, out)?;
        }
    }
    Ok(())
}

pub(crate) fn emit_relationships(
    context: &[Frame],
    subject: &Resource,
    resource: &Resource,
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
            out.push(target.object()?.of(source.subject()?, predicate))?;
        }
    }
    Ok(())
}

pub(crate) fn emit_literals(
    frames: &[Frame],
    properties: &str,
    datatype: Option<Datatype>,
    content: String,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    let object = literal(content, datatype, frames)?;
    emit_property(frames, properties, || Ok(object.clone()), host, out)
}

pub(crate) fn emit_property(
    frames: &[Frame],
    properties: &str,
    object: impl Fn() -> Result<Object, Error>,
    host: Host,
    out: &mut Outbox,
) -> Result<(), Error> {
    let subject = current_subject(frames);
    for predicate in tokens(properties) {
        let Some(predicate) = term_or_iri(predicate, frames, host)? else {
            continue;
        };
        out.push(object()?.of(subject.subject()?, predicate))?;
    }
    Ok(())
}
