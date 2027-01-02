use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, Error, HtmlReader, Xhtml1Reader, XhtmlReader, XmlReader};
use rdf_structural_model::{LanguageTag, Literal, Subject, Term, Triple};

const DOC: &str = "https://example.org/doc";

fn config(bytes: usize) -> Config {
    Config::new(
        Iri::parse_owned(DOC.to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(bytes).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(Iri::parse_owned(DOC.to_owned()).unwrap())
}

async fn html(document: &str, config: &Config) -> Result<Vec<Triple>, Error> {
    let mut reader = HtmlReader::new(document.as_bytes(), config);
    let mut triples = Vec::new();
    while let Some(triple) = reader.next().await? {
        triples.push(triple);
    }
    Ok(triples)
}

fn iri(value: &str) -> Iri<String> {
    Iri::parse_owned(value.to_owned()).unwrap()
}

fn tag(value: &str) -> LanguageTag {
    LanguageTag::try_new(value.to_owned()).unwrap()
}

fn find<'a>(triples: &'a [Triple], predicate: &str) -> &'a Triple {
    triples
        .iter()
        .find(|triple| triple.predicate().as_str() == predicate)
        .unwrap_or_else(|| panic!("no statement with {predicate} in {triples:?}"))
}

#[tokio::test]
async fn misplaced_table_content_stays_where_it_appears() {
    let document = r#"<!DOCTYPE html><body>
        <table about="urn:table"><span property="dc:title">Moved</span><tr><td property="dc:subject">Cell</td></tr></table>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    // Nodes are never moved: no foster parenting out of the table.
    let moved = find(&triples, "http://purl.org/dc/terms/title");
    assert_eq!(moved.subject(), &Subject::Iri(iri("urn:table")));
    let cell = find(&triples, "http://purl.org/dc/terms/subject");
    assert_eq!(cell.subject(), &Subject::Iri(iri("urn:table")));
}

#[tokio::test]
async fn misnested_formatting_closes_locally() {
    let document =
        r#"<p about="urn:a"><b>one<p about="urn:b"><span property="dc:title">two</span></b>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    let title = find(&triples, "http://purl.org/dc/terms/title");
    assert_eq!(title.subject(), &Subject::Iri(iri("urn:b")));
    assert_eq!(title.object(), &Term::Literal(Literal::string("two")));
}

#[tokio::test]
async fn the_byte_limit_bounds_the_document() {
    let document = format!("<p property=\"dc:title\">{}</p>", "x".repeat(256));
    let result = html(&document, &config(128)).await;
    assert!(
        matches!(result, Err(Error::InputLimit { limit: 128 })),
        "{result:?}"
    );
}

#[tokio::test]
async fn base_element_applies_to_the_whole_document() {
    let document = r#"<html about="page"><head><link rel="license" href="lic"><base href="https://example.com/dir/x#frag"></head></html>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    let license = find(&triples, "http://www.w3.org/1999/xhtml/vocab#license");
    assert_eq!(
        license.subject(),
        &Subject::Iri(iri("https://example.com/dir/page"))
    );
    assert_eq!(
        license.object(),
        &Term::Iri(iri("https://example.com/dir/lic"))
    );
}

#[tokio::test]
async fn lang_applies_and_xml_lang_takes_precedence() {
    let document = r#"<div lang="de"><span property="dc:title">Hallo</span><span lang="hu" xml:lang="fr" property="dc:subject">chat</span></div>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    let Term::Literal(title) = find(&triples, "http://purl.org/dc/terms/title").object() else {
        panic!("literal title")
    };
    assert_eq!(title, &Literal::language_tagged("Hallo", tag("de")));
    let Term::Literal(subject) = find(&triples, "http://purl.org/dc/terms/subject").object() else {
        panic!("literal subject")
    };
    assert_eq!(subject, &Literal::language_tagged("chat", tag("fr")));
}

#[tokio::test]
async fn time_values_are_typed_by_lexical_form() {
    let document = r#"<time property="ex:a" datetime="2012-03-18">March</time>
        <time property="ex:b">00:00:00</time>
        <time property="ex:c" datetime="P1D"></time>
        <time property="ex:d" datetime="2012-03-18" datatype="xsd:string"></time>
        <time property="ex:e"> 2012</time>
        <time property="ex:f" datetime="2012-02-30"></time>
        <time property="ex:g">24:30:00</time>"#;
    let document = format!("<body prefix=\"ex: https://example.org/\">{document}</body>");
    let triples = html(&document, &config(4096)).await.unwrap();
    for (predicate, lexical, datatype) in [
        ("a", "2012-03-18", "date"),
        ("b", "00:00:00", "time"),
        ("c", "P1D", "duration"),
        ("d", "2012-03-18", "string"),
        ("e", " 2012", "string"),
        ("f", "2012-02-30", "string"),
        ("g", "24:30:00", "string"),
    ] {
        let Term::Literal(literal) =
            find(&triples, &format!("https://example.org/{predicate}")).object()
        else {
            panic!("literal {predicate}")
        };
        assert_eq!(literal.lexical(), lexical);
        assert_eq!(
            literal.metadata().datatype().as_str(),
            format!("http://www.w3.org/2001/XMLSchema#{datatype}")
        );
    }
}

#[tokio::test]
async fn patterns_are_copied_and_removed_when_referenced() {
    let document = r#"<body vocab="http://schema.org/">
        <div resource="urn:person" typeof="Person"><link property="rdfa:copy" resource="urn:pattern"></div>
        <p resource="urn:pattern" typeof="rdfa:Pattern"><span property="name">Amanda</span></p>
        <p resource="urn:unused" typeof="rdfa:Pattern"><span property="name">Lola</span></p></body>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    let named: Vec<_> = triples
        .iter()
        .filter(|triple| triple.predicate().as_str() == "http://schema.org/name")
        .map(|triple| triple.subject().clone())
        .collect();
    assert_eq!(
        named,
        [
            Subject::Iri(iri("urn:unused")),
            Subject::Iri(iri("urn:person"))
        ]
    );
    assert!(
        triples
            .iter()
            .all(|triple| triple.predicate().as_str() != "http://www.w3.org/ns/rdfa#copy")
    );
}

#[tokio::test]
async fn retained_patterns_are_bounded_by_the_byte_limit() {
    let vocabulary = format!("https://example.org/{}/", "v".repeat(200));
    let properties = "<span property=\"a\">1</span>".repeat(4);
    let document = format!(
        "<body vocab=\"{vocabulary}\"><div about=\"urn:x\"><link property=\"rdfa:copy\" \
         resource=\"urn:p\"></div><p resource=\"urn:p\" typeof=\"rdfa:Pattern\">{properties}</p></body>"
    );
    let result = html(&document, &config(document.len())).await;
    assert!(
        matches!(result, Err(Error::PatternLimit { .. })),
        "{result:?}"
    );
}

#[tokio::test]
async fn link_types_beside_property_are_ignored() {
    let document = r#"<p vocab="http://schema.org/" typeof="Person"><a href="https://example.org/" property="homepage" rel="nofollow">x</a></p>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    let homepage = find(&triples, "http://schema.org/homepage");
    assert_eq!(homepage.object(), &Term::Iri(iri("https://example.org/")));
}

#[tokio::test]
async fn xhtml_vocabulary_terms_belong_to_xhtml1_only() {
    let document = br#"<html xmlns="http://www.w3.org/1999/xhtml"><body><a rel="next" href="n">n</a></body></html>"#;
    let mut xhtml1 = Vec::new();
    let mut reader = Xhtml1Reader::new(document.as_slice(), &config(4096));
    while let Some(triple) = reader.next().await.unwrap() {
        xhtml1.push(triple);
    }
    assert_eq!(
        xhtml1[0].predicate().as_str(),
        "http://www.w3.org/1999/xhtml/vocab#next"
    );
    let mut xhtml5 = Vec::new();
    let mut reader = XhtmlReader::new(document.as_slice(), &config(4096));
    while let Some(triple) = reader.next().await.unwrap() {
        xhtml5.push(triple);
    }
    assert!(xhtml5.is_empty(), "{xhtml5:?}");
}

#[tokio::test]
async fn typed_head_and_body_describe_the_document() {
    let document =
        r#"<html><head typeof="foaf:Document"></head><body typeof="foaf:Page"></body></html>"#;
    let triples = html(document, &config(4096)).await.unwrap();
    assert_eq!(triples.len(), 2);
    for triple in &triples {
        assert_eq!(triple.subject(), &Subject::Iri(iri(DOC)));
    }
}

#[tokio::test]
async fn the_xml_host_keeps_core_rules() {
    let document = br#"<doc><time property="dc:date" datetime="2012-03-18">x</time></doc>"#;
    let mut triples = Vec::new();
    let mut reader = XmlReader::new(document.as_slice(), &config(4096));
    while let Some(triple) = reader.next().await.unwrap() {
        triples.push(triple);
    }
    assert_eq!(triples[0].object(), &Term::Literal(Literal::string("x")));
}

#[tokio::test]
async fn xhtml_reads_only_the_head_ahead_of_the_first_statement() {
    let mut document = br#"<html xmlns="http://www.w3.org/1999/xhtml"><head><base href="https://example.org/based/"/></head><body><p about="s" property="dc:title">T</p>"#.to_vec();
    document.resize(40_000, b' ');
    document.extend_from_slice(b"</body></html>");
    let mut source = document.as_slice();
    {
        let options = config(64_000);
        let mut reader = XhtmlReader::new(&mut source, &options);
        let triple = reader.next().await.unwrap().unwrap();
        assert_eq!(
            triple.subject(),
            &Subject::Iri(iri("https://example.org/based/s"))
        );
    }
    assert_eq!(document.len() - source.len(), 8192);
}

#[tokio::test]
async fn a_failed_reader_yields_no_further_statements() {
    let options = config(4096);
    let mut reader = XmlReader::new(
        br#"<doc about="urn:s" property="dc:title" content="x"><"#.as_slice(),
        &options,
    );
    assert!(reader.next().await.unwrap().is_some());
    assert!(reader.next().await.is_err());
    assert!(matches!(reader.next().await, Err(Error::Failed)));
}

fn assert_send<T: Send>(_: &T) {}

#[test]
fn the_reader_and_its_futures_are_send() {
    let options = config(1 << 20);
    let mut reader = HtmlReader::new(
        &b"<p about=\"urn:s\" property=\"dc:title\">T</p>"[..],
        &options,
    );
    assert_send(&reader);
    assert_send(&reader.next());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reader_runs_on_a_spawned_task() {
    let options = config(1 << 20);
    let task = tokio::spawn(async move {
        let mut reader = HtmlReader::new(
            &b"<p about=\"urn:s\" property=\"dc:title\">T</p>"[..],
            &options,
        );
        let mut count = 0;
        while reader.next().await.unwrap().is_some() {
            count += 1;
        }
        count
    });
    assert_eq!(task.await.unwrap(), 1);
}
