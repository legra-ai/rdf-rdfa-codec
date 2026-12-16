use std::convert::Infallible;
use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, Error, read_xml};
use rdf_structural_model::{LanguageTag, Literal, Subject, Term, Triple};

fn config(bytes: usize, depth: usize) -> Config {
    Config::new(
        Iri::parse_owned("https://example.org/doc".to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(bytes).unwrap()),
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
    let xml = br#"<doc rel="license"/>"#;
    assert!(matches!(
        read_xml(xml.as_slice(), &config(4096, 16), sink).await,
        Err(Error::Unsupported(
            "anonymous resource requires a document scope"
        ))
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

    for first_property in [
        br#"<doc><entry property="license" content="record"/>"#.as_slice(),
        br#"<doc><entry property="license">record</entry>"#.as_slice(),
        br#"<doc><entry property="license" datatype="rdf:XMLLiteral">record</entry>"#.as_slice(),
        br#"<doc><entry property="dc:title" datatype="rdf:XMLLiteral"><child property="license" content="record"/>"#.as_slice(),
    ] {
        let mut xml = first_property.to_vec();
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
}

#[tokio::test]
async fn descendant_text_is_shared_by_overlapping_properties_without_scope_leaks() {
    let xml = concat!(
        r#"<doc about="urn:outer" prefix="ex: urn:ex:" xml:lang="en">"#,
        r#"<entry property="ex:outer">A&amp;<![CDATA[B]]>"#,
        "\r\n",
        r#"<child about="urn:inner" property="ex:inner" xml:lang="fr">C&#x44;</child>"#,
        r#"<!-- ignored --><?note ignored?><child property="ex:explicit" content="supplied">E</child>F</entry>"#,
        r#"<entry property="ex:count" datatype="xsd:integer"><part>12</part></entry></doc>"#,
    );
    let mut triples = Vec::new();
    read_xml(xml.as_bytes(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    let outer = &triples[2];
    assert_eq!(outer.predicate().as_str(), "urn:ex:outer");
    assert_eq!(
        outer.subject(),
        &Subject::Iri(Iri::parse_owned("urn:outer".into()).unwrap())
    );
    let en = LanguageTag::try_new("en".to_owned()).unwrap();
    assert_eq!(
        outer.object(),
        &Term::Literal(Literal::language_tagged("A&B\nCDEF", en))
    );
    let inner = &triples[0];
    assert_eq!(inner.predicate().as_str(), "urn:ex:inner");
    assert_eq!(
        inner.subject(),
        &Subject::Iri(Iri::parse_owned("urn:inner".into()).unwrap())
    );
    let fr = LanguageTag::try_new("fr".to_owned()).unwrap();
    assert_eq!(
        inner.object(),
        &Term::Literal(Literal::language_tagged("CD", fr))
    );
    let Term::Literal(count) = triples[3].object() else {
        panic!("expected typed literal");
    };
    assert_eq!(count.lexical(), "12");
    assert_eq!(
        count.metadata().datatype().as_str(),
        "http://www.w3.org/2001/XMLSchema#integer"
    );
}

#[tokio::test]
async fn named_type_statements_share_the_about_subject_with_its_properties() {
    let xml = br#"<doc about="parent" prefix="ex: urn:class:" xml:base="people/" typeof="foaf:Person ex:Customer">
        <child property="foaf:name">Tess</child>
        <child about="child" typeof="ex:Person" property="foaf:name" content="Lee"/>
    </doc>"#;
    let mut result = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        result.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(result.len(), 5);
    let parent =
        Subject::Iri(Iri::parse_owned("https://example.org/people/parent".into()).unwrap());
    let child = Subject::Iri(Iri::parse_owned("https://example.org/people/child".into()).unwrap());
    let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    for (index, expected, subject) in [
        (0, "http://xmlns.com/foaf/0.1/Person", &parent),
        (1, "urn:class:Customer", &parent),
        (3, "urn:class:Person", &child),
    ] {
        assert_eq!(result[index].subject(), subject);
        assert_eq!(result[index].predicate().as_str(), rdf_type);
        assert_eq!(
            result[index].object(),
            &Term::Iri(Iri::parse_owned(expected.into()).unwrap())
        );
    }
    assert_eq!(result[2].subject(), &parent);
    assert_eq!(result[4].subject(), &child);
}

#[tokio::test]
async fn requires_a_scope_before_emitting_an_implicit_typed_resource() {
    let xml = br#"<doc about="urn:parent"><child typeof="foaf:Person" property="foaf:name" content="Lee"/></doc>"#;
    let result = read_xml(xml.as_slice(), &config(4096, 16), async |_| {
        Err("unexpected triple")
    })
    .await;
    assert!(matches!(
        result,
        Err(Error::Unsupported(
            "anonymous resource requires a document scope"
        ))
    ));
}

#[tokio::test]
async fn named_relations_switch_descendant_subject_and_restore_the_parent_scope() {
    let xml = br#"<doc about="urn:parent" prefix="ex: urn:pred:">
      <link about="urn:source" resource="target" xml:base="links/" rel="ex:knows" rev="ex:knownBy" property="ex:label" content="named">
        <wrap><label property="ex:name">Target</label></wrap>
      </link>
      <label property="ex:name">Parent</label>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 5);
    let source = Iri::parse_owned("urn:source".into()).unwrap();
    let target = Iri::parse_owned("https://example.org/links/target".into()).unwrap();
    assert_eq!(triples[0].predicate().as_str(), "urn:pred:knows");
    assert_eq!(triples[0].subject(), &Subject::Iri(source.clone()));
    assert_eq!(triples[0].object(), &Term::Iri(target.clone()));
    assert_eq!(triples[1].predicate().as_str(), "urn:pred:knownBy");
    assert_eq!(triples[1].subject(), &Subject::Iri(target.clone()));
    assert_eq!(triples[1].object(), &Term::Iri(source.clone()));
    assert_eq!(triples[2].subject(), &Subject::Iri(source));
    assert_eq!(triples[3].subject(), &Subject::Iri(target));
    assert_eq!(
        triples[4].subject(),
        &Subject::Iri(Iri::parse_owned("urn:parent".into()).unwrap())
    );
}

#[tokio::test]
async fn unscoped_incomplete_relations_are_refused_before_any_type_statements() {
    let xml = br#"<doc about="urn:parent" typeof="foaf:Person" rel="foaf:knows"/>"#;
    let result = read_xml(xml.as_slice(), &config(4096, 16), async |_| {
        Err("unexpected triple")
    })
    .await;
    assert!(matches!(
        result,
        Err(Error::Unsupported(
            "anonymous resource requires a document scope"
        ))
    ));
}

#[tokio::test]
async fn explicit_resource_properties_keep_the_named_subject_for_descendants() {
    let xml = br#"<doc prefix="ex: urn:pred:" xml:lang="en">
        <entry about="urn:s" property="ex:link ex:related" resource="target" xml:base="objects/">
            <label property="ex:label">Label</label>
        </entry>
        <entry about="urn:s" property="ex:label" resource="ignored" content="literal"/>
        <entry about="urn:s" property="ex:count" resource="ignored" datatype="xsd:integer">007</entry>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 5);
    let subject = Subject::Iri(Iri::parse_owned("urn:s".into()).unwrap());
    assert!(triples.iter().all(|triple| triple.subject() == &subject));
    let target = Term::Iri(Iri::parse_owned("https://example.org/objects/target".into()).unwrap());
    assert_eq!(triples[0].predicate().as_str(), "urn:pred:link");
    assert_eq!(triples[1].predicate().as_str(), "urn:pred:related");
    assert_eq!(triples[0].object(), &target);
    assert_eq!(triples[1].object(), &target);
    for (triple, lexical) in triples[2..].iter().zip(["Label", "literal", "007"]) {
        let Term::Literal(literal) = triple.object() else {
            panic!("expected literal for {lexical}");
        };
        assert_eq!(literal.lexical(), lexical);
    }
}

#[tokio::test]
async fn resource_property_sink_is_awaited_before_the_element_closes() {
    let (mut output, input) = tokio::io::duplex(512);
    use tokio::io::AsyncWriteExt;
    output
        .write_all(br#"<doc about="urn:s" property="dc:relation" resource="urn:o">"#)
        .await
        .unwrap();
    let config = config(4096, 16);
    let result = read_xml(input, &config, async |triple| {
        assert_eq!(
            triple.object(),
            &Term::Iri(Iri::parse_owned("urn:o".into()).unwrap())
        );
        Err("sink refusal")
    });
    tokio::pin!(result);
    let poll = std::future::poll_fn(|cx| {
        use std::future::Future;
        std::task::Poll::Ready(result.as_mut().poll(cx))
    })
    .await;
    assert!(matches!(
        poll,
        std::task::Poll::Ready(Err(Error::Sink("sink refusal")))
    ));
}

#[tokio::test]
async fn named_iri_endpoints_follow_resource_href_src_precedence() {
    let xml = br#"<doc xml:base="links/" prefix="ex: urn:expanded:">
        <a about="urn:s" property="dc:relation" resource="chosen" href="ignored" src="ignored"/>
        <a about="urn:s" rel="dc:relation" href="next" src="ignored"/>
        <a about="urn:s" rev="dc:relation" src="ex:literal-iri"/>
        <a about="urn:s" property="dc:relation" href="ignored" content="literal"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    for (index, value) in [
        "https://example.org/links/chosen",
        "https://example.org/links/next",
    ]
    .into_iter()
    .enumerate()
    {
        assert_eq!(
            triples[index].object(),
            &Term::Iri(Iri::parse_owned(value.into()).unwrap())
        );
    }
    assert_eq!(
        triples[2].subject(),
        &Subject::Iri(Iri::parse_owned("ex:literal-iri".into()).unwrap())
    );
    assert_eq!(
        triples[3].object(),
        &Term::Literal(Literal::string("literal"))
    );
}

#[tokio::test]
async fn default_vocabulary_is_scoped_and_declared_on_the_base_iri() {
    let xml = br#"<doc about="urn:subject" xml:base="dir/" vocab="../vocab/">
        <label property="na&#xEF;ve/path" content="first"/>
        <nested vocab="urn:inner:"><label property="label" content="second"/></nested>
        <reset vocab=""><label property="dc:title" content="third"/></reset>
        <label property="label" content="fourth"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    let declaration = "http://www.w3.org/ns/rdfa#usesVocabulary";
    assert_eq!(
        triples
            .iter()
            .map(|t| t.predicate().as_str())
            .collect::<Vec<_>>(),
        [
            declaration,
            "https://example.org/vocab/naïve/path",
            declaration,
            "urn:inner:label",
            "http://purl.org/dc/terms/title",
            "https://example.org/vocab/label",
        ]
    );
    let base = Subject::Iri(Iri::parse_owned("https://example.org/dir/".into()).unwrap());
    assert_eq!(triples[0].subject(), &base);
    assert_eq!(triples[2].subject(), &base);
    assert_eq!(
        triples[0].object(),
        &Term::Iri(Iri::parse_owned("https://example.org/vocab/".into()).unwrap())
    );
}

#[tokio::test]
async fn iri_property_uses_inherited_subject_without_about() {
    let xml = br#"<doc about="urn:subject">
        <entry property="dc:relation" href="target">
            <label property="dc:title">Label</label>
        </entry>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 2);
    let subject = Subject::Iri(Iri::parse_owned("urn:subject".into()).unwrap());
    assert_eq!(triples[0].subject(), &subject);
    assert_eq!(triples[1].subject(), &subject);
    assert_eq!(
        triples[0].object(),
        &Term::Iri(Iri::parse_owned("https://example.org/target".into()).unwrap())
    );
}

#[tokio::test]
async fn named_relationships_use_the_inherited_parent_object() {
    let xml = br#"<doc about="urn:root">
        <a rel="dc:relation" resource="urn:first">
            <b rev="dc:relation" href="urn:second"><c property="dc:title">Second</c></b>
        </a>
        <d property="dc:title">Root</d>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    let subject = |name: &str| Subject::Iri(Iri::parse_owned(name.to_owned()).unwrap());
    let object = |name: &str| Term::Iri(Iri::parse_owned(name.to_owned()).unwrap());
    assert_eq!(triples.len(), 4);
    assert_eq!(triples[0].subject(), &subject("urn:root"));
    assert_eq!(triples[0].object(), &object("urn:first"));
    assert_eq!(triples[1].subject(), &subject("urn:second"));
    assert_eq!(triples[1].object(), &object("urn:first"));
    assert_eq!(triples[2].subject(), &subject("urn:second"));
    assert_eq!(triples[3].subject(), &subject("urn:root"));
}

#[tokio::test]
async fn named_safe_curies_expand_in_about_and_resource() {
    let xml = br#"<doc prefix="ex: https://example.org/" about="[ex:subject]">
      <entry property="dc:relation" resource="[ex:target]"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 1);
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("https://example.org/subject".into()).unwrap())
    );
    assert_eq!(
        triples[0].object(),
        &Term::Iri(Iri::parse_owned("https://example.org/target".into()).unwrap())
    );
}

#[tokio::test]
async fn blank_curies_share_identity_only_inside_the_supplied_scope() {
    let xml = br#"<doc about="[_:first]">
      <entry rel="dc:relation" resource="_:second">
        <label property="dc:title">Second</label>
      </entry>
      <entry about="_:second" property="dc:relation" resource="[_:first]"/>
    </doc>"#;
    for scope in ["urn:import:one", "urn:import:two"] {
        let scope = Iri::parse_owned(scope.to_owned()).unwrap();
        let config = config(4096, 16).with_blank_node_scope(scope.clone());
        let mut triples = Vec::new();
        read_xml(xml.as_slice(), &config, async |triple| {
            triples.push(triple);
            Ok::<_, Infallible>(())
        })
        .await
        .unwrap();
        let first =
            rdf_structural_model::BlankNodeId::try_new(scope.clone(), "first".into()).unwrap();
        let second = rdf_structural_model::BlankNodeId::try_new(scope, "second".into()).unwrap();
        assert_eq!(triples.len(), 3);
        assert_eq!(triples[0].subject(), &Subject::BlankNode(first.clone()));
        assert_eq!(triples[0].object(), &Term::BlankNode(second.clone()));
        assert_eq!(triples[1].subject(), &Subject::BlankNode(second.clone()));
        assert_eq!(triples[2].subject(), &Subject::BlankNode(second));
        assert_eq!(triples[2].object(), &Term::BlankNode(first));
    }
}

#[tokio::test]
async fn root_and_relationship_targets_can_be_typed_without_about() {
    let xml = br#"<doc typeof="foaf:Document">
        <link rel="foaf:primaryTopic" href="urn:topic" typeof="foaf:Person">
            <label property="foaf:name">Lee</label>
        </link>
        <label property="dc:title">Document</label>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    let doc = Subject::Iri(Iri::parse_owned("https://example.org/doc".into()).unwrap());
    let topic = Subject::Iri(Iri::parse_owned("urn:topic".into()).unwrap());
    assert_eq!(triples.len(), 5);
    assert_eq!(triples[0].subject(), &doc);
    assert_eq!(triples[1].subject(), &topic);
    assert_eq!(triples[2].subject(), &doc);
    assert_eq!(triples[3].subject(), &topic);
    assert_eq!(triples[4].subject(), &doc);
    assert_eq!(
        triples[0].predicate().as_str(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#type"
    );
    assert_eq!(triples[1].predicate(), triples[0].predicate());
    assert_eq!(
        triples[0].object(),
        &Term::Iri(Iri::parse_owned("http://xmlns.com/foaf/0.1/Document".into()).unwrap())
    );
    assert_eq!(
        triples[1].object(),
        &Term::Iri(Iri::parse_owned("http://xmlns.com/foaf/0.1/Person".into()).unwrap())
    );
}

#[tokio::test]
async fn named_typed_resources_follow_the_property_subject_rules() {
    let xml = br#"<doc about="urn:document">
        <entry typeof="foaf:Person" resource="urn:standalone">
            <label property="foaf:name">Stand-alone</label>
        </entry>
        <link property="foaf:primaryTopic" typeof="foaf:Person" href="urn:topic">
            <label property="foaf:name">Topic</label>
        </link>
        <label typeof="foaf:Document" src="urn:other" property="dc:title" content="Other"/>
        <label property="dc:title">Document</label>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    let subject = |iri: &str| Subject::Iri(Iri::parse_owned(iri.to_owned()).unwrap());
    let type_iri = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    assert_eq!(triples.len(), 8);
    for (index, expected, predicate) in [
        (0, "urn:standalone", type_iri),
        (1, "urn:standalone", "http://xmlns.com/foaf/0.1/name"),
        (2, "urn:topic", type_iri),
        (3, "urn:document", "http://xmlns.com/foaf/0.1/primaryTopic"),
        (4, "urn:topic", "http://xmlns.com/foaf/0.1/name"),
        (5, "urn:other", type_iri),
        (6, "urn:other", "http://purl.org/dc/terms/title"),
        (7, "urn:document", "http://purl.org/dc/terms/title"),
    ] {
        assert_eq!(triples[index].subject(), &subject(expected));
        assert_eq!(triples[index].predicate().as_str(), predicate);
    }
    assert_eq!(
        triples[3].object(),
        &Term::Iri(Iri::parse_owned("urn:topic".into()).unwrap())
    );
}

#[tokio::test]
async fn anonymous_typed_nodes_are_fresh_and_follow_the_property_subject_rules() {
    let xml = br#"<doc about="urn:parent">
        <person typeof="foaf:Person" property="foaf:name" content="Lee"/>
        <topic typeof="foaf:Document" property="foaf:primaryTopic">
            <label property="dc:title">Topic</label>
        </topic>
        <friend typeof="foaf:Person" rel="foaf:knows" property="dc:relation"/>
        <explicit about="[_:generated%201]" property="foaf:name" content="Explicit"/>
        <label property="dc:title">Parent</label>
    </doc>"#;
    let scope = Iri::parse_owned("urn:scope".into()).unwrap();
    let config = config(4096, 16).with_blank_node_scope(scope.clone());
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config, async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 10);
    let blank = |index: usize| {
        let Subject::BlankNode(blank) = triples[index].subject() else {
            panic!("type subject must be a blank node");
        };
        assert_eq!(blank.scope(), &scope);
        blank
    };
    let person = blank(0);
    let topic = blank(2);
    let friend = blank(5);
    let explicit = blank(8);
    for (left, right) in [
        (person, topic),
        (person, friend),
        (topic, friend),
        (friend, explicit),
    ] {
        assert_ne!(left, right);
    }
    assert_eq!(triples[1].subject(), triples[0].subject());
    assert_eq!(triples[3].object(), &Term::BlankNode(topic.clone()));
    assert_eq!(triples[4].subject(), triples[2].subject());
    assert_eq!(triples[6].object(), &Term::BlankNode(friend.clone()));
    assert_eq!(triples[7].object(), &Term::BlankNode(friend.clone()));
    let parent = Subject::Iri(Iri::parse_owned("urn:parent".into()).unwrap());
    for index in [3, 6, 7, 9] {
        assert_eq!(triples[index].subject(), &parent);
    }
}

#[tokio::test]
async fn incomplete_relationships_complete_for_each_branch_through_wrappers() {
    let xml = br#"<doc about="urn:parent" prefix="ex: urn:outer:">
        <link rel="ex:forward" rev="ex:reverse">
            <wrapper prefix="ex: urn:inner:"><child about="urn:first">
              <label property="ex:name">First</label>
            </child></wrapper>
            <child about="urn:second"/>
            <empty><wrapper/></empty>
        </link>
        <label property="ex:name">Parent</label>
    </doc>"#;
    let config =
        config(4096, 16).with_blank_node_scope(Iri::parse_owned("urn:scope".into()).unwrap());
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config, async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 6);
    let subject = |name: &str| Subject::Iri(Iri::parse_owned(name.to_owned()).unwrap());
    let object = |name: &str| Term::Iri(Iri::parse_owned(name.to_owned()).unwrap());
    for child in ["urn:first", "urn:second"] {
        for (source, predicate, target) in [
            ("urn:parent", "urn:outer:forward", child),
            (child, "urn:outer:reverse", "urn:parent"),
        ] {
            assert!(
                triples
                    .iter()
                    .any(|triple| triple.subject() == &subject(source)
                        && triple.predicate().as_str() == predicate
                        && triple.object() == &object(target))
            );
        }
    }
    assert!(
        triples
            .iter()
            .any(|triple| triple.subject() == &subject("urn:first")
                && triple.predicate().as_str() == "urn:inner:name")
    );
    assert!(
        triples
            .iter()
            .any(|triple| triple.subject() == &subject("urn:parent")
                && triple.predicate().as_str() == "urn:outer:name")
    );
}

#[tokio::test]
async fn empty_blank_curies_share_a_distinct_document_identity() {
    let xml = br#"<doc about="urn:parent">
        <entry rel="dc:relation" resource="[_:]"/>
        <entry about="_:" property="dc:title">Default blank</entry>
        <entry about="_:empty%20reference" property="dc:title">Labelled blank</entry>
        <entry typeof="foaf:Person"/>
    </doc>"#;
    let scope = Iri::parse_owned("urn:scope".into()).unwrap();
    let config = config(4096, 16).with_blank_node_scope(scope.clone());
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config, async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    let Term::BlankNode(default) = triples[0].object() else {
        panic!("empty CURIE did not produce a blank");
    };
    assert_eq!(default.scope(), &scope);
    assert_eq!(triples[1].subject(), &Subject::BlankNode(default.clone()));
    assert_ne!(triples[1].subject(), triples[2].subject());
    assert_ne!(triples[1].subject(), triples[3].subject());
}

#[tokio::test]
async fn unicode_curie_prefixes_use_the_same_case_rules_as_ascii() {
    let xml = r#"<doc xmlns:É="urn:namespace:" prefix="É: urn:prefix:" about="[é:item]">
        <entry property="É:name" content="First"/>
        <entry prefix="é: urn:child:" property="É:name" content="Second"/>
        <entry property="é:name" content="Third"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_bytes(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 3);
    let subject = Subject::Iri(Iri::parse_owned("urn:prefix:item".into()).unwrap());
    for (triple, expected) in
        triples
            .iter()
            .zip(["urn:prefix:name", "urn:child:name", "urn:prefix:name"])
    {
        assert_eq!(triple.subject(), &subject);
        assert_eq!(triple.predicate().as_str(), expected);
    }
}

#[tokio::test]
async fn namespace_references_are_normalized_before_curie_expansion() {
    let xml = br#"<doc xmlns:ex="https://example.org/?a&amp;b=" about="urn:subject">
        <entry property="ex:value" content="Value"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 1);
    assert_eq!(
        triples[0].predicate().as_str(),
        "https://example.org/?a&b=value"
    );
}

#[tokio::test]
async fn namespace_references_are_normalized_before_qualified_attribute_dispatch() {
    let xml = br#"<doc xmlns:h="http://www.w3.org/1999/xhtm&#108;" h:about="urn:subject">
        <entry h:property="dc:title" h:content="Title"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 1);
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("urn:subject".into()).unwrap())
    );
    assert_eq!(
        triples[0].predicate().as_str(),
        "http://purl.org/dc/terms/title"
    );
    assert_eq!(
        triples[0].object(),
        &Term::Literal(Literal::string("Title"))
    );
}

#[tokio::test]
async fn escaped_reserved_namespace_cannot_be_bound_to_another_prefix() {
    let xml = br#"<doc xmlns:other="http://www.w3.org/XML/1998/namespac&#101;"
        other:base="urn:wrong:" about="urn:subject"/>"#;
    let result = read_xml(xml.as_slice(), &config(4096, 16), async |_| {
        Err("unexpected triple")
    })
    .await;
    assert!(matches!(
        result,
        Err(Error::Syntax("invalid reserved XML namespace binding"))
    ));
}

#[tokio::test]
async fn unbound_terms_do_not_suppress_resolved_tokens_after_vocab_reset() {
    let xml = br#"<doc about="urn:subject" vocab="urn:outer:" xml:lang="en">
        <entry about="urn:subject" vocab="" typeof="unknown foaf:Person" property="unknown dc:title"
            datatype="unknown" content="Title"/>
        <entry vocab="" rel="unknown dc:relation" rev="unknown dc:source" href="urn:target"/>
        <entry property="unknown" content="Outer vocabulary"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(
        triples
            .iter()
            .map(|t| t.predicate().as_str())
            .collect::<Vec<_>>(),
        [
            "http://www.w3.org/ns/rdfa#usesVocabulary",
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
            "http://purl.org/dc/terms/title",
            "http://purl.org/dc/terms/relation",
            "http://purl.org/dc/terms/source",
            "urn:outer:unknown",
        ]
    );
    assert_eq!(
        triples[2].object(),
        &Term::Literal(Literal::language_tagged(
            "Title",
            LanguageTag::try_new("en".to_owned()).unwrap()
        ))
    );
}

#[tokio::test]
async fn standalone_endpoints_establish_subjects_for_pending_edges_and_descendants() {
    let xml = br#"<doc about="urn:parent">
        <link rel="dc:relation">
            <image src="urn:image"><label property="dc:title">Image</label></image>
        </link>
        <entry href="urn:literal-subject" property="dc:title" content="Literal"/>
        <entry about="urn:explicit" resource="urn:ignored"><label property="dc:title">Explicit</label></entry>
        <label property="dc:title">Parent</label>
    </doc>"#;
    let config =
        config(4096, 16).with_blank_node_scope(Iri::parse_owned("urn:scope".into()).unwrap());
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config, async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 5);
    let iri = |value: &str| Iri::parse_owned(value.to_owned()).unwrap();
    for (triple, expected) in triples.iter().zip([
        "urn:parent",
        "urn:image",
        "urn:literal-subject",
        "urn:explicit",
        "urn:parent",
    ]) {
        assert_eq!(triple.subject(), &Subject::Iri(iri(expected)));
    }
    assert_eq!(triples[0].object(), &Term::Iri(iri("urn:image")));
}

#[tokio::test]
async fn ignored_safe_curies_do_not_mask_inherited_subjects_or_valid_endpoints() {
    let xml = br#"<doc about="[unknown:root]" rel="dc:relation" resource="[]" href="urn:target"
        typeof="foaf:Person">
        <label about="[unknown:child]" property="dc:title">Inherited target</label>
        <entry resource="[unknown:other]" href="urn:other" property="dc:relation"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    let iri = |value: &str| Iri::parse_owned(value.to_owned()).unwrap();
    assert_eq!(triples[0].subject(), &Subject::Iri(iri("urn:target")));
    assert_eq!(
        triples[1].subject(),
        &Subject::Iri(iri("https://example.org/doc"))
    );
    assert_eq!(triples[1].object(), &Term::Iri(iri("urn:target")));
    assert_eq!(triples[2].subject(), &Subject::Iri(iri("urn:target")));
    assert_eq!(triples[3].object(), &Term::Iri(iri("urn:other")));
}

#[tokio::test]
async fn xml_literal_canonicalizes_descendant_text_and_ignores_content() {
    let input = br#"<doc about="urn:s" xml:lang="en"><outer property="dc:title"><inner property="dc:description" datatype="rdf:XMLLiteral" content="ignored">a&amp;<![CDATA[<&]]>&#13;&#10;</inner></outer></doc>"#;
    let mut triples = Vec::new();
    read_xml(input.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 2);
    let Term::Literal(xml) = triples[0].object() else {
        panic!("expected XML literal");
    };
    assert_eq!(
        xml.metadata().datatype().as_str(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral"
    );
    assert_eq!(xml.lexical(), "a&amp;&lt;&amp;&#xD;\n");
    assert_eq!(
        triples[1].object(),
        &Term::Literal(Literal::language_tagged(
            "a&<&\r\n",
            LanguageTag::try_new("en".to_owned()).unwrap()
        ))
    );
}

#[tokio::test]
async fn xml_literal_preserves_child_markup_namespace_scope_and_rdfa_statements() {
    let input = br#"<doc about="urn:s" xmlns:Q="urn:outer" xmlns:unused="urn:unused" xmlns="urn:default"><literal property="dc:description" datatype="rdf:XMLLiteral">a&amp;<!--comment--><plain property="dc:title" value="Q:T">first</plain><Q:child xmlns:Q="urn:rebound" property="dc:creator" value="Q:T">second</Q:child><Q:last xmlns=""/><?end x?></literal><sibling property="dc:publisher" content="third"/></doc>"#;
    let mut triples = Vec::new();
    read_xml(input.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 4);
    for triple in &triples {
        assert_eq!(
            triple.subject(),
            &Subject::Iri(Iri::parse_owned("urn:s".to_owned()).unwrap())
        );
    }
    assert_eq!(
        triples[0].predicate().as_str(),
        "http://purl.org/dc/terms/title"
    );
    assert_eq!(
        triples[0].object(),
        &Term::Literal(Literal::string("first"))
    );
    assert_eq!(
        triples[1].predicate().as_str(),
        "http://purl.org/dc/terms/creator"
    );
    assert_eq!(
        triples[1].object(),
        &Term::Literal(Literal::string("second"))
    );
    assert_eq!(
        triples[2].predicate().as_str(),
        "http://purl.org/dc/terms/description"
    );
    let Term::Literal(literal) = triples[2].object() else {
        panic!("expected XML literal");
    };
    assert_eq!(
        literal.metadata().datatype().as_str(),
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral"
    );
    assert_eq!(
        literal.lexical(),
        concat!(
            "a&amp;<!--comment-->",
            r#"<plain xmlns="urn:default" xmlns:Q="urn:outer" xmlns:unused="urn:unused" property="dc:title" value="Q:T">first</plain>"#,
            r#"<Q:child xmlns="urn:default" xmlns:Q="urn:rebound" xmlns:unused="urn:unused" property="dc:creator" value="Q:T">second</Q:child>"#,
            r#"<Q:last xmlns:Q="urn:outer" xmlns:unused="urn:unused"></Q:last>"#,
            "<?end x?>",
        )
    );
    assert_eq!(
        triples[3].predicate().as_str(),
        "http://purl.org/dc/terms/publisher"
    );
    assert_eq!(
        triples[3].object(),
        &Term::Literal(Literal::string("third"))
    );
}

#[tokio::test]
async fn overlapping_xml_literals_omit_their_own_elements_and_share_capture() {
    let input = br#"<doc about="urn:s" xmlns:p="urn:one"><outer property="dc:description" datatype="rdf:XMLLiteral">A<inner xmlns:p="urn:two" property="dc:title" datatype="rdf:XMLLiteral"><p:x><![CDATA[<&]]></p:x></inner>B</outer></doc>"#;
    let mut output = Vec::new();
    read_xml(input.as_slice(), &config(4096, 16), async |triple| {
        output.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(output.len(), 2);
    let [inner, outer] = output.as_slice() else {
        unreachable!()
    };
    let Term::Literal(inner) = inner.object() else {
        panic!("expected inner XML literal")
    };
    let Term::Literal(outer) = outer.object() else {
        panic!("expected outer XML literal")
    };
    assert_eq!(inner.lexical(), r#"<p:x xmlns:p="urn:two">&lt;&amp;</p:x>"#);
    assert_eq!(
        outer.lexical(),
        r#"A<inner xmlns:p="urn:two" datatype="rdf:XMLLiteral" property="dc:title"><p:x>&lt;&amp;</p:x></inner>B"#
    );
}

#[tokio::test]
async fn overlapping_xml_literals_are_not_charged_twice_for_shared_input() {
    let cap = rdf_reasoning::RDF_XML_LITERAL_MAX_BYTES;
    let content_size = cap * 3 / 4;
    let opening = r#"<doc><outer property="dc:description" datatype="rdf:XMLLiteral"><inner property="dc:title" datatype="rdf:XMLLiteral">"#;
    let mut input = opening.to_owned();
    input.extend(std::iter::repeat_n('x', content_size));
    input.push_str("</inner></outer></doc>");
    let mut lengths = Vec::new();
    read_xml(
        input.as_bytes(),
        &config(input.len() + 1, 16),
        async |triple| {
            let Term::Literal(literal) = triple.object() else {
                panic!("expected XML literal")
            };
            lengths.push(literal.lexical().len());
            Ok::<_, Infallible>(())
        },
    )
    .await
    .unwrap();
    assert_eq!(
        lengths,
        [
            content_size,
            content_size + r#"<inner datatype="rdf:XMLLiteral" property="dc:title"></inner>"#.len(),
        ]
    );
}

#[tokio::test]
async fn xml_literal_bound_applies_before_literal_close() {
    use rdf_reasoning::{RDF_XML_LITERAL_MAX_BYTES, RdfXmlCanonicalError};
    use tokio::io::AsyncWriteExt;

    let prefix = r#"<doc property="dc:description" datatype="rdf:XMLLiteral">"#;
    let mut input = prefix.as_bytes().to_vec();
    input.resize(prefix.len() + RDF_XML_LITERAL_MAX_BYTES + 1, b'x');
    input.extend_from_slice(b"&#13;");
    let (mut sender, source) = tokio::io::duplex(input.len());
    sender.write_all(&input).await.unwrap();
    let result = read_xml(source, &config(input.len() + 1024, 16), async |_| {
        Ok::<_, Infallible>(())
    })
    .await;
    assert!(matches!(
        result,
        Err(Error::XmlLiteral(RdfXmlCanonicalError::InputTooLarge))
    ));
}

#[tokio::test]
async fn non_iri_tokens_leave_other_rdfa_attribute_values_intact() {
    let xml = br#"<doc about="urn:subject" prefix=": urn:wrong: ex: urn:example:">
        <entry property="[_:blank] _:blank [ex:ignored] :name ex:label" content="Value"/>
    </doc>"#;
    let mut predicates = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        predicates.push(triple.predicate().as_str().to_owned());
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(
        predicates,
        [
            "http://www.w3.org/1999/xhtml/vocab#name",
            "urn:example:label"
        ]
    );
}

#[tokio::test]
async fn relative_prefix_bindings_resolve_after_expansion_in_the_use_scope() {
    let xml = br#"<doc prefix="ex: relative/#" xmlns:n="vocab/#" about="urn:subject">
        <entry xml:base="nested/" about="[ex:item]" property="ex:label n:name" content="Value"/>
        <entry property="ex:label" content="Document"/>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 3);
    let nested =
        Subject::Iri(Iri::parse_owned("https://example.org/nested/relative/#item".into()).unwrap());
    assert_eq!(triples[0].subject(), &nested);
    assert_eq!(triples[1].subject(), &nested);
    assert_eq!(
        triples[0].predicate().as_str(),
        "https://example.org/nested/relative/#label"
    );
    assert_eq!(
        triples[1].predicate().as_str(),
        "https://example.org/nested/vocab/#name"
    );
    assert_eq!(
        triples[2].predicate().as_str(),
        "https://example.org/relative/#label"
    );
}

#[tokio::test]
async fn xml_literal_preserves_comments_and_processing_instructions() {
    let xml = br#"<doc about="urn:subject">
        <entry property="dc:title" datatype="rdf:XMLLiteral">A<!-- &amp; --><?example data?>B</entry>
        <entry property="dc:title">C<!-- hidden --><?example hidden?>D</entry>
    </doc>"#;
    let mut triples = Vec::new();
    read_xml(xml.as_slice(), &config(4096, 16), async |triple| {
        triples.push(triple);
        Ok::<_, Infallible>(())
    })
    .await
    .unwrap();
    assert_eq!(triples.len(), 2);
    assert_eq!(
        triples[0].object(),
        &Term::Literal(
            Literal::typed(
                "A<!-- &amp; --><?example data?>B",
                Iri::parse_owned("http://www.w3.org/1999/02/22-rdf-syntax-ns#XMLLiteral".into())
                    .unwrap()
            )
            .unwrap()
        )
    );
    assert_eq!(triples[1].object(), &Term::Literal(Literal::string("CD")));
}

fn iri(text: &str) -> Iri<String> {
    Iri::parse_owned(text.to_owned()).unwrap()
}

fn list_values(graph: &[Triple], head: &Term) -> Vec<Term> {
    let mut values = Vec::new();
    let mut node = head;
    while let Term::BlankNode(label) = node {
        assert!(values.len() < graph.len(), "cycle in generated collection");
        let entries = |predicate: &str| {
            let statements: Vec<_> = graph
                .iter()
                .filter(|triple| {
                    triple.subject() == &Subject::BlankNode(label.clone())
                        && triple.predicate().as_str() == predicate
                })
                .collect();
            assert_eq!(
                statements.len(),
                1,
                "expected one {predicate} per list cell"
            );
            statements[0].object()
        };
        values.push(entries("http://www.w3.org/1999/02/22-rdf-syntax-ns#first").clone());
        node = entries("http://www.w3.org/1999/02/22-rdf-syntax-ns#rest");
    }
    assert_eq!(
        node,
        &Term::Iri(iri("http://www.w3.org/1999/02/22-rdf-syntax-ns#nil"))
    );
    values
}

fn lists_at(graph: &[Triple], subject: &str, predicate: &str) -> Vec<Vec<Term>> {
    graph
        .iter()
        .filter(|triple| {
            triple.subject() == &Subject::Iri(iri(subject))
                && triple.predicate().as_str() == predicate
        })
        .map(|triple| list_values(graph, triple.object()))
        .collect()
}

async fn collect_inlist(input: &[u8]) -> Vec<Triple> {
    let mut graph = Vec::new();
    read_xml(
        input,
        &config(8192, 24).with_blank_node_scope(iri("urn:doc-scope")),
        async |triple| {
            graph.push(triple);
            Ok::<_, Infallible>(())
        },
    )
    .await
    .unwrap();
    graph
}

#[tokio::test]
async fn inlist_preserves_order_for_deferred_and_nested_values() {
    let xml = br#"<doc about="urn:s" prefix="ex: urn:ex:">
      <p property="ex:list" inlist="">a<i property="ex:list" inlist="">b</i></p>
      <p rel="ex:list" rev="ex:reverse" href="urn:target" inlist="any-value"/>
      <p property="ex:list" inlist="" content="c"/>
    </doc>"#;
    let graph = collect_inlist(xml.as_slice()).await;
    assert_eq!(
        lists_at(&graph, "urn:s", "urn:ex:list"),
        vec![vec![
            Term::Literal(Literal::string("ab")),
            Term::Literal(Literal::string("b")),
            Term::Iri(iri("urn:target")),
            Term::Literal(Literal::string("c")),
        ]]
    );
    assert!(graph.contains(&Triple::new(
        Subject::Iri(iri("urn:target")),
        iri("urn:ex:reverse"),
        Term::Iri(iri("urn:s"))
    )));
}

#[tokio::test]
async fn inlist_separates_repeated_subject_scopes_and_implicit_object_contexts() {
    let xml = br#"<doc about="urn:outer" prefix="ex: urn:ex:">
      <div about="urn:same"><p property="ex:list" inlist="" content="one"/></div>
      <div about="urn:same"><p property="ex:list" inlist="" content="two"/></div>
      <p property="ex:list" inlist="" content="outer"/>
      <span rel="ex:edge" resource="urn:target"><p property="ex:list" inlist="" content="inner"/></span>
    </doc>"#;
    let graph = collect_inlist(xml.as_slice()).await;
    assert_eq!(
        lists_at(&graph, "urn:same", "urn:ex:list"),
        vec![
            vec![Term::Literal(Literal::string("one"))],
            vec![Term::Literal(Literal::string("two"))],
        ]
    );
    assert_eq!(
        lists_at(&graph, "urn:outer", "urn:ex:list"),
        vec![vec![Term::Literal(Literal::string("outer"))]]
    );
    assert_eq!(
        lists_at(&graph, "urn:target", "urn:ex:list"),
        vec![vec![Term::Literal(Literal::string("inner"))]]
    );
}

#[tokio::test]
async fn hanging_inlist_relations_complete_against_the_captured_list_even_after_scope_changes() {
    let xml = br#"<doc about="urn:s" prefix="ex: urn:ex:">
      <p rel="ex:empty" inlist=""/>
      <p rel="ex:list" inlist=""><wrap><a href="urn:first"/></wrap><a href="urn:second"/></p>
      <p property="ex:asserted" resource="[_:list%20cell%200]" />
    </doc>"#;
    let graph = collect_inlist(xml.as_slice()).await;
    assert_eq!(lists_at(&graph, "urn:s", "urn:ex:empty"), vec![vec![]]);
    assert_eq!(
        lists_at(&graph, "urn:s", "urn:ex:list"),
        vec![vec![
            Term::Iri(iri("urn:first")),
            Term::Iri(iri("urn:second")),
        ]]
    );
    assert!(graph.iter().any(|triple| {
        triple.predicate().as_str() == "urn:ex:asserted" &&
            matches!(triple.object(), Term::BlankNode(node) if node.label() == "list%20cell%200") &&
            graph.iter().all(|candidate| {
                candidate.predicate().as_str() != "http://www.w3.org/1999/02/22-rdf-syntax-ns#first"
                    || !matches!((candidate.subject(), triple.object()), (Subject::BlankNode(a), Term::BlankNode(b)) if a == b)
            })
    }));
}

#[tokio::test]
async fn rdfa_list_items_apply_backpressure_before_the_closing_element() {
    use std::{
        cell::Cell,
        future::{Future, pending},
        pin::pin,
        task::Poll,
    };

    let mut xml = br#"<doc prefix="ex: urn:ex:" about="urn:s"><p property="ex:list" content="first" inlist=""/>"#.to_vec();
    xml.resize(20_000, b' ');
    xml.extend_from_slice(b"</doc>");
    let mut source = xml.as_slice();
    let options = config(32_000, 16).with_blank_node_scope(iri("urn:scope"));
    let calls = Cell::new(0);
    {
        let mut read = pin!(read_xml(&mut source, &options, async |triple| {
            calls.set(calls.get() + 1);
            assert_eq!(
                triple.predicate().as_str(),
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#first"
            );
            pending::<Result<(), Infallible>>().await
        }));
        std::future::poll_fn(|cx| {
            assert!(read.as_mut().poll(cx).is_pending());
            assert!(read.as_mut().poll(cx).is_pending());
            Poll::Ready(())
        })
        .await;
    }
    assert_eq!(calls.get(), 1);
    assert_eq!(xml.len() - source.len(), 8192);
}

#[tokio::test]
async fn rdfa_list_budget_counts_live_predicates_and_releases_closed_scopes() {
    let options = config(4096, 16)
        .with_blank_node_scope(iri("urn:scope"))
        .with_list_limit(NonZeroUsize::new(1).unwrap());
    let sink = async |_: Triple| Ok::<_, Infallible>(());
    let valid = br#"<doc>
      <div about="urn:a"><p inlist="" property="urn:list" content="one"/></div>
      <div about="urn:b"><p inlist="" property="urn:list" content="two"/></div>
    </doc>"#;
    read_xml(valid.as_slice(), &options, sink).await.unwrap();
    let invalid = br#"<doc>
      <p inlist="" property="urn:list" content="one"/><p inlist="" property="urn:other" content="two"/>
    </doc>"#;
    assert!(matches!(
        read_xml(invalid.as_slice(), &options, sink).await,
        Err(Error::ListLimit { limit: 1 })
    ));

    let no_scope = br#"<doc inlist="" property="urn:list" content="one"/>"#;
    assert!(matches!(
        read_xml(no_scope.as_slice(), &config(4096, 16), sink).await,
        Err(Error::Unsupported("RDFa list requires a document scope"))
    ));
}
