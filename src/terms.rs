//! Term, CURIE, IRI and literal helpers shared by the processing steps.

use iri_namespace::NameSyntax;
use iri_rfc3987::{Iri, IriRef};
use rdf_structural_model::{Literal, Subject, Term};

use crate::curie::CurieScope;
use crate::frame::Frame;
use crate::host::Host;
use crate::statement::{Datatype, Object};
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
    datatype: Option<Datatype>,
    frames: &[Frame],
) -> Result<Object, Error> {
    if let Some(datatype) = datatype {
        return Object::typed(content, datatype);
    }
    let language = frames
        .iter()
        .rev()
        .find_map(|frame| frame.language.as_ref());
    Ok(Object::implied(match language {
        Some(Some(tag)) => Literal::language_tagged(content, tag.clone()),
        _ => Literal::string(content),
    }))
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
    if let Some(iri) = CurieScope::expand(frames.iter().rev(), token, NameSyntax::Rdfa, base)? {
        return Ok(Some(iri));
    }
    parse_iri(token.to_owned()).map(Some)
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

/// The most bytes in a base, a vocabulary or a prefix namespace. The IRIs of
/// all terms inside its element can repeat it.
const DECLARED_IRI_BYTES: usize = 4096;

/// Check the length of an IRI that a document declares for later use.
pub(crate) fn check_declared(iri: &str) -> Result<(), Error> {
    if iri.len() > DECLARED_IRI_BYTES {
        return Err(Error::DeclaredIriLimit {
            limit: DECLARED_IRI_BYTES,
        });
    }
    Ok(())
}

/// As [`resolve`], for a base or a vocabulary.
pub(crate) fn resolve_declared(reference: &str, base: &Iri<String>) -> Result<Iri<String>, Error> {
    check_declared(reference)?;
    let iri = resolve(reference, base)?;
    check_declared(iri.as_str())?;
    Ok(iri)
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
    // Only control characters and U+FFFE and U+FFFF are refused; the last two
    // start with the byte 0xEF. The loop has no branch, so it can compare
    // many bytes at once.
    let doubtful = text.bytes().fold(false, |doubtful, byte| {
        doubtful | (byte < b' ') & !xml_space(byte) | (byte == 0xef)
    });
    if !doubtful || text.chars().all(xml_char) {
        Ok(())
    } else {
        Err(Error::Syntax("invalid XML character"))
    }
}

#[cfg(test)]
mod tests {
    use super::{check_xml, xml_char};

    #[test]
    fn text_is_checked_as_its_characters_are() {
        for character in '\0'..=char::MAX {
            let text = character.encode_utf8(&mut [0; 4]).to_owned();
            assert_eq!(
                check_xml(&text).is_ok(),
                xml_char(character),
                "{character:?}"
            );
        }
    }
}
