//! Statement emission for relationships, properties and lists.

use rdf_structural_model::{Subject, Term, Triple};

use iri_rfc3987::Iri;

use crate::Error;
use crate::frame::{Frame, current_subject};
use crate::host::Host;
use crate::lists::Lists;
use crate::terms::{literal, resource_term, term_or_iri, tokens};

pub(crate) async fn append_list_values<F, E>(
    frames: &[Frame],
    owner: usize,
    predicates: Option<&str>,
    object: &Term,
    lists: &mut Lists<'_>,
    host: Host,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    for predicate in predicates.into_iter().flat_map(tokens) {
        if let Some(predicate) = term_or_iri(predicate, frames, host)? {
            lists.append(owner, predicate, object.clone(), sink).await?;
        }
    }
    Ok(())
}

pub(crate) async fn emit_relationships<F, E>(
    context: &[Frame],
    subject: &Subject,
    resource: &Subject,
    rel: Option<&str>,
    rev: Option<&str>,
    host: Host,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    for (source, predicates, target) in [(subject, rel, resource), (resource, rev, subject)] {
        for predicate in predicates.into_iter().flat_map(tokens) {
            let Some(predicate) = term_or_iri(predicate, context, host)? else {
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

pub(crate) async fn emit_literals<F, E>(
    frames: &[Frame],
    properties: &str,
    datatype: Option<Iri<String>>,
    content: String,
    host: Host,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let object = Term::Literal(literal(content, datatype, frames)?);
    emit_property(frames, properties, object, host, sink).await
}

pub(crate) async fn emit_property<F, E>(
    frames: &[Frame],
    properties: &str,
    object: Term,
    host: Host,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let subject = current_subject(frames);
    for predicate in tokens(properties) {
        let Some(predicate) = term_or_iri(predicate, frames, host)? else {
            continue;
        };
        sink(Triple::new(subject.clone(), predicate, object.clone()))
            .await
            .map_err(Error::Sink)?;
    }
    Ok(())
}
