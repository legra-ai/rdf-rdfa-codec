//! Term, CURIE, IRI and literal helpers shared by the processing steps.

use iri_rfc3987::{Iri, IriRef};
use rdf_structural_model::{Literal, Subject, Term};

use crate::curie::Curie;
use crate::frame::Frame;
use crate::host::Host;
use crate::{Error, initial_context};

pub(crate) fn resource_term(resource: Subject) -> Term {
    match resource {
        Subject::Iri(iri) => Term::Iri(iri),
        Subject::BlankNode(blank) => Term::BlankNode(blank),
        Subject::Extension(never) => match never {},
    }
}
pub(crate) fn literal(
    content: String,
    datatype: Option<Iri<String>>,
    frames: &[Frame],
) -> Result<Literal, Error> {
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

pub(crate) fn term_or_iri(
    token: &str,
    frames: &[Frame],
    host: Host,
) -> Result<Option<Iri<String>>, Error> {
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
        return initial_context::term(token, host)
            .map(|iri| parse_iri(iri.to_owned()))
            .transpose();
    }
    let base = frames
        .iter()
        .rev()
        .find_map(|frame| frame.prefix_base.as_ref().or(frame.base.as_ref()))
        .expect("the root frame has a base");
    if let Some(curie) = Curie::parse(token)
        && let Some(iri) = curie.expand(frames.iter().rev(), base)?
    {
        return Ok(Some(iri));
    }
    parse_iri(token.to_owned()).map(Some)
}

pub(crate) fn expanded_iri(value: String, base: &Iri<String>) -> Result<Iri<String>, Error> {
    match Iri::parse_owned(value) {
        Ok(iri) => Ok(iri),
        Err((_, reference)) => resolve(&reference, base),
    }
}

pub(crate) fn parse_iri(value: String) -> Result<Iri<String>, Error> {
    Iri::parse_owned(value).map_err(|_| Error::Syntax("invalid RDF IRI"))
}

pub(crate) fn resolve(reference: &str, base: &Iri<String>) -> Result<Iri<String>, Error> {
    IriRef::parse(reference)
        .map_err(|_| Error::Syntax("invalid IRI reference"))?
        .resolve_against(base)
        .map_err(|_| Error::Syntax("invalid relative IRI"))
}

pub(crate) fn tokens(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| c.is_ascii() && xml_space(c as u8))
        .filter(|token| !token.is_empty())
}

pub(crate) fn xml_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\r' | b'\n' | b'\t')
}

pub(crate) fn xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r' | '\u{20}'..='\u{d7ff}' | '\u{e000}'..='\u{fffd}' | '\u{10000}'..='\u{10ffff}')
}

pub(crate) fn check_xml(text: &str) -> Result<(), Error> {
    if text.chars().all(xml_char) {
        Ok(())
    } else {
        Err(Error::Syntax("invalid XML character"))
    }
}
