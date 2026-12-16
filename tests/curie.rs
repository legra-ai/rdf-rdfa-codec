//! CURIE expansion through scoped prefix mappings and the initial context.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, Error, XmlReader};
use rdf_structural_model::Triple;

async fn drain(xml: &[u8]) -> Result<Vec<Triple>, Error> {
    let config = Config::new(
        Iri::parse_owned("https://example.org/doc".to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(4096).unwrap()),
        NonZeroUsize::new(16).unwrap(),
    );
    let mut reader = XmlReader::new(xml, &config);
    let mut triples = Vec::new();
    while let Some(triple) = reader.next().await? {
        triples.push(triple);
    }
    Ok(triples)
}

async fn predicates(xml: &[u8]) -> Vec<String> {
    drain(xml)
        .await
        .unwrap()
        .iter()
        .map(|triple| triple.predicate().as_str().to_owned())
        .collect()
}

#[tokio::test]
async fn prefixes_match_case_insensitively_in_every_scope() {
    let xml = br#"<doc about="urn:s" prefix="EX: urn:ex:" xmlns:Ns="urn:ns:">
        <p property="ex:a Ex:b NS:c FOAF:name" content="v"/>
    </doc>"#;
    assert_eq!(
        predicates(xml).await,
        [
            "urn:ex:a",
            "urn:ex:b",
            "urn:ns:c",
            "http://xmlns.com/foaf/0.1/name"
        ]
    );
}

#[tokio::test]
async fn scoped_bindings_shadow_the_initial_context_and_inner_scopes_win() {
    let xml = br#"<doc about="urn:s" prefix="foaf: urn:outer:">
        <p property="foaf:a" content="v"/>
        <q prefix="foaf: urn:inner:"><p property="foaf:b" content="v"/></q>
    </doc>"#;
    assert_eq!(predicates(xml).await, ["urn:outer:a", "urn:inner:b"]);
}

#[tokio::test]
async fn empty_prefix_names_the_xhtml_vocabulary_and_references_may_hold_colons() {
    let xml = br#"<doc about="urn:s" prefix="ex: urn:ex/">
        <p property=":next ex:column:test schema:a:b" content="v"/>
    </doc>"#;
    assert_eq!(
        predicates(xml).await,
        [
            "http://www.w3.org/1999/xhtml/vocab#next",
            "urn:ex/column:test",
            "http://schema.org/a:b"
        ]
    );
}

#[tokio::test]
async fn unbound_prefixes_and_network_paths_fall_back_to_full_iris() {
    let xml = br#"<doc about="urn:s" prefix="ex: urn:ex:">
        <p property="unbound:x ex://host/y" content="v"/>
    </doc>"#;
    assert_eq!(predicates(xml).await, ["unbound:x", "ex://host/y"]);
}

#[tokio::test]
async fn the_blank_node_prefix_cannot_be_declared() {
    let xml = br#"<doc about="urn:s" prefix="_: urn:blank:">
        <p about="[_:x]" property="dc:title" content="v"/>
    </doc>"#;
    let triples = drain(xml).await;
    // `_` is never a prefix mapping, so `[_:x]` stays a blank-node CURIE
    // and needs a document scope.
    assert!(matches!(triples, Err(Error::Unsupported(_))));
}

#[tokio::test]
async fn invalid_prefix_labels_are_rejected() {
    for prefix in [r#"prefix="1ex: urn:ex:""#, r#"prefix="e:x: urn:ex:""#] {
        let xml = format!(r#"<doc about="urn:s" {prefix}/>"#);
        assert!(
            matches!(drain(xml.as_bytes()).await, Err(Error::Syntax(_))),
            "{prefix}"
        );
    }
}
