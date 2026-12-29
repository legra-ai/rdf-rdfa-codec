//! `RDFa` in a web page as a format for a program that takes any.
#![cfg(feature = "format")]

mod unreliable;

use std::{num::NonZeroU64, sync::Arc};

use iri_rfc3987::Iri;
use owl_structural_model::{
    DocumentBytes, DocumentLocation, DocumentSyntax, FormatError, FormatErrorKind, FormatInput,
    TripleFormat, TripleReader,
};
use rdf_rdfa_codec::{Error, RdfaFormat};
use rdf_structural_model::{Subject, Term, Triple};
use unreliable::Unreliable;

const SHOP: &str = r#"<!DOCTYPE html><html xmlns="http://www.w3.org/1999/xhtml" prefix="e: urn:e:"><head><title>Shop</title></head><body>
<div about="urn:e:a" rel="e:p"><p typeof="">
<a rel="e:q" href="item">Item</a></p></div>
"#;
const END: &str = "</body></html>";

fn location(iri: &str) -> DocumentLocation {
    DocumentLocation::new(Iri::parse(iri).expect("an IRI").into())
}

/// The triples of `source`, up to the first error.
async fn read<S: DocumentBytes + 'static>(
    source: S,
    location: &str,
) -> (Vec<Triple>, Option<FormatError>) {
    let location = self::location(location);
    let mut input = FormatInput::new(source, &location, DocumentSyntax::Rdfa);
    let mut reader = RdfaFormat.triples(&mut input).await.unwrap();
    let mut triples = Vec::new();
    loop {
        match reader.next_triple().await {
            Ok(Some(triple)) => triples.push(triple),
            Ok(None) => {
                assert!(reader.passed_over().is_nothing());
                return (triples, None);
            }
            Err(error) => return (triples, Some(error)),
        }
    }
}

fn text(text: &str) -> Arc<[u8]> {
    text.as_bytes().into()
}

#[tokio::test]
async fn it_gives_the_triples_of_the_document_at_its_location() {
    assert!(RdfaFormat.reads(DocumentSyntax::Rdfa));
    assert!(!RdfaFormat.reads(DocumentSyntax::Turtle));
    let (here, error) = read(text(&format!("{SHOP}{END}")), "file:///data/shop").await;
    assert!(error.is_none(), "{error:?}");
    let (there, _) = read(text(&format!("{SHOP}{END}")), "file:///other/shop").await;
    let item = |triples: &[Triple]| {
        triples.iter().find_map(|triple| match triple.object() {
            Term::Iri(iri) => Some(iri.as_str().to_owned()),
            _ => None,
        })
    };
    assert_eq!(item(&here).as_deref(), Some("file:///data/item"));
    assert_eq!(item(&there).as_deref(), Some("file:///other/item"));
    let node = |triples: &[Triple]| {
        triples.iter().find_map(|triple| match triple.subject() {
            Subject::BlankNode(node) => Some(node.clone()),
            _ => None,
        })
    };
    assert!(node(&here).is_some());
    assert_ne!(node(&here), node(&there));
}

#[tokio::test]
async fn an_error_has_its_line_and_the_error_of_the_codec() {
    // HTML has no broken documents, but XHTML has.
    let document = format!("{SHOP}<e:a></e:b>{END}");
    let (triples, error) = read(text(&document), "file:///shop.xhtml").await;
    let error = error.expect("an error");
    assert_eq!(triples.len(), 2);
    assert_eq!(error.kind(), FormatErrorKind::Decode);
    assert_eq!(error.position().map(|at| at.line()), NonZeroU64::new(4));
    assert!(error.cause().unwrap().is::<Error>());
}

/// A valid document beyond a limit is not a broken one.
#[tokio::test]
async fn a_document_beyond_a_limit_is_an_error_of_that_kind() {
    let document = {
        let nested = 1000;
        let (open, close) = ("<div>".repeat(nested), "</div>".repeat(nested));
        format!("{SHOP}{open}{close}{END}")
    };
    let (_, error) = read(text(&document), "file:///shop").await;
    let error = error.expect("an error");
    assert_eq!(error.kind(), FormatErrorKind::Limit, "{error}");
}

/// A connection that breaks after the statements is not the fault of the
/// document.
#[tokio::test]
async fn a_source_that_fails_halfway_is_not_a_broken_document() {
    let source = Unreliable {
        text: SHOP.to_owned(),
        whole: 0,
    };
    let (triples, error) = read(source, "file:///shop").await;
    let error = error.expect("an error");
    assert_eq!(triples.len(), 2);
    assert_eq!(error.kind(), FormatErrorKind::Source, "{error}");
}

/// JSON-LD in a page is not read, and the reader says so, in both kinds of
/// pages.
#[tokio::test]
async fn scripts_with_json_ld_are_counted() {
    let script = r#"<script type="application/ld+json">{"@id": "urn:e:b"}</script>"#;
    let page = format!("{SHOP}{script}<script>let a = 1;</script>{script}{END}");
    for name in ["file:///shop.html", "file:///shop.XHTML"] {
        let location = location(name);
        let mut input = FormatInput::new(text(&page), &location, DocumentSyntax::Rdfa);
        let mut reader = RdfaFormat.triples(&mut input).await.unwrap();
        let mut triples = 0;
        while reader.next_triple().await.unwrap().is_some() {
            triples += 1;
        }
        assert_eq!(
            (triples, reader.passed_over().json_ld_scripts),
            (2, 2),
            "{name}"
        );
    }
}
