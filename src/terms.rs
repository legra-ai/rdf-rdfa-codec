//! Term, CURIE, IRI and literal helpers shared by the processing steps.

use iri_rfc3987::{Iri, IriRef};
use rdf_structural_model::{Literal, Subject, Term};

use crate::frame::Frame;
use crate::host::Host;
use crate::{Error, initial_context};

pub(crate) const XHTML_VOCAB: &str = "http://www.w3.org/1999/xhtml/vocab#";

pub(crate) fn resource_term(resource: Subject) -> Term {
    match resource {
        Subject::Iri(iri) => Term::Iri(iri),
        Subject::BlankNode(blank) => Term::BlankNode(blank),
        Subject::Extension(never) => match never {},
    }
}
pub(crate) fn literal<E>(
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

pub(crate) fn term_or_iri<E>(
    token: &str,
    frames: &[Frame],
    host: Host,
) -> Result<Option<Iri<String>>, Error<E>> {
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
    if let Some(value) = expanded(token, frames.iter().rev()) {
        let base = frames
            .iter()
            .rev()
            .find_map(|frame| frame.prefix_base.as_ref().or(frame.base.as_ref()))
            .expect("the root frame has a base");
        return expanded_iri(value, base).map(Some);
    }
    parse_iri(token.to_owned()).map(Some)
}

pub(crate) fn expanded<'a>(token: &str, frames: impl Iterator<Item = &'a Frame>) -> Option<String> {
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

pub(crate) fn expanded_iri<E>(value: String, base: &Iri<String>) -> Result<Iri<String>, Error<E>> {
    match Iri::parse_owned(value) {
        Ok(iri) => Ok(iri),
        Err((_, reference)) => resolve(&reference, base),
    }
}

pub(crate) fn parse_iri<E>(value: String) -> Result<Iri<String>, Error<E>> {
    Iri::parse_owned(value).map_err(|_| Error::Syntax("invalid RDF IRI"))
}

pub(crate) fn resolve<E>(reference: &str, base: &Iri<String>) -> Result<Iri<String>, Error<E>> {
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

pub(crate) fn check_xml<E>(text: &str) -> Result<(), Error<E>> {
    if text.chars().all(xml_char) {
        Ok(())
    } else {
        Err(Error::Syntax("invalid XML character"))
    }
}
