use std::convert::Infallible;
use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{Config, Error, read_xml};
use rdf_structural_model::{LanguageTag, Literal, Subject, Term, Triple};

fn config(bytes: usize, depth: usize) -> Config {
    Config::new(
        Iri::parse_owned("https://example.org/doc".to_owned()).unwrap(),
        NonZeroUsize::new(bytes).unwrap(),
        NonZeroUsize::new(depth).unwrap(),
    )
}

#[tokio::test]
async fn resolves_scoped_properties_subjects_and_literal_metadata() {
    let xml = br#"<doc prefix="ex: https://example.org/vocab#" xml:base="dir/" xml:lang="en" about="thing">
        <entry prefix="EX: https://example.net/ns#" property="ex:title dc:title" content="A &amp; B"/>
        <entry property="ex:count" datatype="xsd:integer" content="007"/>
        <entry xml:lang="" property="ex:title" content="plain"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    for triple in &triples {
        let Subject::Iri(iri) = triple.subject() else {
            panic!("expected named subject");
        };
        assert_eq!(iri.as_str(), "https://example.org/dir/thing");
    }
    assert_eq!(
        triples[0].predicate().as_str(),
        "https://example.net/ns#title"
    );
    assert_eq!(
        triples[1].predicate().as_str(),
        "http://purl.org/dc/terms/title"
    );
    assert_eq!(
        triples[2].predicate().as_str(),
        "https://example.org/vocab#count"
    );
    let Term::Literal(title) = triples[0].object() else {
        panic!("expected a literal");
    };
    assert_eq!(title.lexical(), "A & B");
    assert_eq!(
        title,
        &Literal::language_tagged("A & B", LanguageTag::try_new("en".to_owned()).unwrap())
    );
    let Term::Literal(count) = triples[2].object() else {
        panic!("expected a literal");
    };
    assert_eq!(count.lexical(), "007");
    assert_eq!(
        count.metadata().datatype().as_str(),
        "http://www.w3.org/2001/XMLSchema#integer"
    );
    let Term::Literal(plain) = triples[3].object() else {
        panic!("expected a literal");
    };
    assert_eq!(plain, &Literal::string("plain"));
}

#[tokio::test]
async fn refuses_unsupported_graph_construction_and_bounds_input() {
    let sink = async |_: Triple| Ok::<_, Infallible>(());
    let xml = br#"<doc rel="license" href="license"/>"#;
    assert!(matches!(
        read_xml(xml.as_slice(), &config(4096, 16), sink).await,
        Err(Error::Unsupported("rel"))
    ));
    assert!(matches!(
        read_xml(xml.as_slice(), &config(4, 16), sink).await,
        Err(Error::InputLimit { limit: 4 })
    ));
    assert!(matches!(
        read_xml(b"<doc><child/></doc>".as_slice(), &config(4096, 1), sink).await,
        Err(Error::DepthLimit { limit: 1 })
    ));
}

#[tokio::test]
async fn stalled_sink_stops_reads_at_the_input_buffer() {
    use std::future::{Future, pending};
    use std::pin::pin;
    use std::task::Poll;

    let mut xml = br#"<doc property="license" content="record">"#.to_vec();
    xml.resize(20_000, b' ');
    xml.extend_from_slice(b"</doc>");
    let mut source = xml.as_slice();
    let options = config(32_000, 16);
    {
        let mut read = pin!(read_xml(&mut source, &options, async |_| {
            pending::<Result<(), Infallible>>().await
        }));
        std::future::poll_fn(|cx| {
            assert!(read.as_mut().poll(cx).is_pending());
            assert!(read.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert_eq!(xml.len() - source.len(), 8192);
}
