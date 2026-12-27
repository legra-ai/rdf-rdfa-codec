//! Streaming behaviour and element-stack rules of the HTML+RDFa reader.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, HtmlReader};
use rdf_structural_model::{Literal, Subject, Term, Triple};

const DOC: &str = "https://example.org/doc";

fn config(bytes: usize) -> Config {
    Config::new(
        Iri::parse_owned(DOC.to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(bytes).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(Iri::parse_owned(DOC.to_owned()).unwrap())
}

async fn html(document: &str) -> Vec<Triple> {
    let mut reader = HtmlReader::new(document.as_bytes(), &config(1 << 20));
    let mut triples = Vec::new();
    while let Some(triple) = reader.next().await.unwrap() {
        triples.push(triple);
    }
    triples
}

#[tokio::test]
async fn the_first_statement_needs_only_the_first_slice() {
    let mut document = br#"<p about="urn:s" property="dc:title">T</p>"#.to_vec();
    document.resize(40_000, b' ');
    let mut source = document.as_slice();
    let options = config(64_000);
    let mut reader = HtmlReader::new(&mut source, &options);
    assert!(reader.next().await.unwrap().is_some());
    drop(reader);
    // The first bytes may name the encoding of the page.
    assert_eq!(document.len() - source.len(), 1024);
}

#[tokio::test]
async fn implied_end_tags_close_paragraphs_and_list_items() {
    let triples = html(
        r#"<body prefix="ex: urn:ex:"><p about="urn:p" property="ex:a">one<div property="ex:b">two</div>
        <ul about="urn:list"><li property="ex:c">x<li property="ex:c">y</ul>"#,
    )
    .await;
    let mut values: Vec<_> = triples
        .iter()
        .map(|triple| (triple.subject().clone(), triple.object().clone()))
        .collect();
    values.sort_by_key(|(_, object)| format!("{object:?}"));
    let p = Subject::Iri(Iri::parse_owned("urn:p".to_owned()).unwrap());
    let list = Subject::Iri(Iri::parse_owned("urn:list".to_owned()).unwrap());
    let doc = Subject::Iri(Iri::parse_owned(DOC.to_owned()).unwrap());
    let literal = |value: &str| Term::Literal(Literal::string(value));
    assert_eq!(
        values,
        [
            (p, literal("one")),
            (doc, literal("two")),
            (list.clone(), literal("x")),
            (list, literal("y")),
        ]
    );
}

#[tokio::test]
async fn raw_text_is_not_markup() {
    let triples = html(
        r#"<script property="dc:title">if (a < b) { x = '<span about="urn:no">'; }</script><style about="urn:no"></style>"#,
    )
    .await;
    assert_eq!(triples.len(), 1, "{triples:?}");
    assert_eq!(
        triples[0].object(),
        &Term::Literal(Literal::string(
            r#"if (a < b) { x = '<span about="urn:no">'; }"#
        ))
    );
}

#[tokio::test]
async fn late_html_and_body_attributes_are_ignored() {
    let triples = html(
        r#"<p>text</p><body typeof="foaf:Page"><html about="urn:late" property="dc:title" content="t">"#,
    )
    .await;
    assert!(triples.is_empty(), "{triples:?}");
}

#[tokio::test]
async fn base_is_honoured_only_before_the_body() {
    let triples =
        html(r#"<p about="a" property="dc:title">t</p><base href="https://example.com/">"#).await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("https://example.org/a".to_owned()).unwrap())
    );
    let triples =
        html(r#"<html><base href="https://example.com/"><p about="a" property="dc:title">t</p>"#)
            .await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("https://example.com/a".to_owned()).unwrap())
    );
}

#[tokio::test]
async fn character_references_are_decoded() {
    let triples =
        html(r#"<p property="dc:title" about="urn:a&amp;b">&lt;&#x41;&eacute;&gt;</p>"#).await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("urn:a&b".to_owned()).unwrap())
    );
    assert_eq!(triples[0].object(), &Term::Literal(Literal::string("<Aé>")));
}
