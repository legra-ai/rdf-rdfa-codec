use std::collections::BTreeMap;
use std::convert::Infallible;
use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::{BlankNode, GraphName, Literal, NamedNode, Quad, Term};
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use oxigraph::store::Store;
use rdf_rdfa_codec::{Config, Error, read_xml};
use rdf_structural_model::{LiteralFacets, Subject, Term as RdfTerm, Triple};
use regex::Regex;
use serde_json::Value;

const FIXTURES: &str = include_str!("w3c/xml-fixtures.jsonl");
const MANIFEST: &str = include_str!("w3c/manifest.ttl");
const BASELINE: &str = include_str!("w3c/xml-baseline.tsv");
const SUITE: &str = "http://rdfa.info/test-suite/test-cases/rdfa1.1/xml";

fn evaluate(store: &Store, query: &str, base: &str) -> QueryResults<'static> {
    SparqlEvaluator::new()
        .with_base_iri(base)
        .unwrap()
        .parse_query(query)
        .unwrap_or_else(|error| panic!("query for {base}: {error}"))
        .on_store(store)
        .execute()
        .unwrap()
}

fn render_paths(source: &str, rewrite: &Regex) -> String {
    rewrite
        .replace_all(source, "${1}.xml")
        .replace("$TCPATH", SUITE)
}

fn render_xml(markup: &str, rewrite: &Regex) -> String {
    // The XML branch of get_test_content at the pinned suite revision.
    let mut header = Vec::new();
    let mut mappings = String::new();
    let mut body = String::new();
    let mut found_head = false;
    let mut in_json = false;
    for line in markup.split_inclusive('\n') {
        if line.contains("<head") {
            found_head = true;
        } else if line.contains('{') {
            in_json = true;
        }
        if found_head {
            body.push_str(line);
        } else {
            found_head = line.contains("http://www.w3.org/2000/svg");
            if in_json {
                mappings.push_str(line.trim());
                in_json = !line.contains('}');
            } else {
                header.push(line.trim());
            }
        }
    }
    let prefix = if mappings.is_empty() {
        String::new()
    } else {
        let mappings: Value = serde_json::from_str(&mappings).unwrap();
        let pairs = mappings
            .as_object()
            .unwrap()
            .iter()
            .map(|(prefix, iri)| format!("{prefix}: {}", iri.as_str().unwrap()))
            .collect::<Vec<_>>()
            .join(" ");
        format!(" prefix=\"{pairs}\"")
    };
    let header = header.join("\n");
    let attributes = if header.is_empty() {
        String::new()
    } else {
        format!(" {header}")
    };
    let body = render_paths(&body, rewrite);
    format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<root{prefix}{attributes}>\n{body}</root>")
}

fn insert(store: &Store, triple: &Triple) {
    let blank = |label: &str| {
        BlankNode::new(format!(
            "b{}",
            label
                .bytes()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>()
        ))
        .unwrap()
    };
    let named = |iri: &str| NamedNode::new(iri).unwrap();
    let subject = match triple.subject() {
        Subject::Iri(iri) => named(iri.as_str()).into(),
        Subject::BlankNode(id) => blank(id.label()).into(),
        Subject::Extension(never) => match *never {},
    };
    let object = match triple.object() {
        RdfTerm::Iri(iri) => Term::from(named(iri.as_str())),
        RdfTerm::BlankNode(id) => Term::from(blank(id.label())),
        RdfTerm::Literal(literal) => Term::from(match literal.metadata().facets() {
            LiteralFacets::None => Literal::new_typed_literal(
                literal.lexical(),
                named(literal.metadata().datatype().as_str()),
            ),
            LiteralFacets::Language(language) => {
                Literal::new_language_tagged_literal(literal.lexical(), language.as_str()).unwrap()
            }
            LiteralFacets::Directional { .. } => panic!("unexpected directional RDFa literal"),
        }),
        RdfTerm::Triple(_) => panic!("unexpected RDFa triple term"),
        RdfTerm::Extension(never) => match *never {},
    };
    store
        .insert(&Quad {
            subject,
            predicate: named(triple.predicate().as_str()),
            object,
            graph_name: GraphName::DefaultGraph,
        })
        .unwrap();
}

#[tokio::test]
async fn qualifies_the_pinned_xml_rdfa_manifest() {
    let store = Store::new().unwrap();
    store
        .load_from_reader(
            RdfParser::from_format(RdfFormat::Turtle),
            MANIFEST.as_bytes(),
        )
        .unwrap();
    let QueryResults::Solutions(rows) = evaluate(
        &store,
        r#"
        PREFIX test: <http://www.w3.org/2006/03/test-description#>
        PREFIX rdfatest: <http://rdfa.info/vocabs/rdfa-test#>
        SELECT ?case ?expected ?option WHERE {
            ?case a test:TestCase; rdfatest:rdfaVersion "rdfa1.1";
                rdfatest:hostLanguage "xml".
            OPTIONAL { ?case test:expectedResults ?expected }
            OPTIONAL { ?case rdfatest:queryParam ?option }
        } ORDER BY ?case
        "#,
        SUITE,
    ) else {
        panic!("manifest must return solutions")
    };
    let mut fixtures: BTreeMap<_, _> = FIXTURES
        .lines()
        .map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            (row["id"].as_str().unwrap().to_owned(), row)
        })
        .collect();
    let rewrite = Regex::new(r"([0-9]{4})\.xhtml").unwrap();
    let mut report = String::new();
    for row in rows {
        let row = row.unwrap();
        let Some(Term::NamedNode(case)) = row.get("case") else {
            panic!("case must be named")
        };
        let id = case.as_str().rsplit('/').next().unwrap();
        let fixture = fixtures
            .remove(id)
            .unwrap_or_else(|| panic!("missing fixture {id}"));
        let expected = match row.get("expected") {
            Some(Term::Literal(value)) => value.value().parse::<bool>().unwrap(),
            None => true,
            _ => panic!("invalid expected ASK for {id}"),
        };
        let result = if row.get("option").is_some() {
            "unsupported-option".to_owned()
        } else {
            let doc = render_xml(fixture["markup"].as_str().unwrap(), &rewrite);
            let base = format!("{SUITE}/{id}.xml");
            let query_text = render_paths(fixture["query"].as_str().unwrap(), &rewrite);
            let query = SparqlEvaluator::new()
                .with_base_iri(base.clone())
                .unwrap()
                .parse_query(&query_text)
                .unwrap_or_else(|error| panic!("query for {base}: {error}"));
            let config = Config::new(
                Iri::parse_owned(base.clone()).unwrap(),
                NonZeroUsize::new(1024 * 1024).unwrap(),
                NonZeroUsize::new(128).unwrap(),
            )
            .with_blank_node_scope(Iri::parse_owned(base.clone()).unwrap());
            let graph = Store::new().unwrap();
            match read_xml(doc.as_bytes(), &config, async |triple| {
                insert(&graph, &triple);
                Ok::<_, Infallible>(())
            })
            .await
            {
                Ok(()) => {
                    let QueryResults::Boolean(actual) = query.on_store(&graph).execute().unwrap()
                    else {
                        panic!("fixture {id} did not give an ASK result")
                    };
                    if actual == expected {
                        "pass"
                    } else {
                        "wrong-ask"
                    }
                    .to_owned()
                }
                Err(Error::Unsupported(reason)) => format!("unsupported: {reason}"),
                Err(Error::Syntax(reason)) => format!("syntax: {reason}"),
                Err(Error::Xml(error)) => format!("xml: {error}"),
                Err(error) => panic!("unexpected harness error {id}: {error}"),
            }
        };
        report.push_str(&format!("{id}\t{expected}\t{result}\n"));
    }
    assert!(
        fixtures.is_empty(),
        "unreferenced fixtures: {:?}",
        fixtures.keys()
    );
    print!("{report}");
    assert_eq!(report, BASELINE);
}

#[tokio::test]
async fn qualifies_pinned_inlist_cases_with_the_xml_wrapper() {
    const INLIST: &str = include_str!("w3c/inlist-fixtures.jsonl");
    let rewrite = Regex::new(r"([0-9]{4})\.xhtml").unwrap();
    let rows: Vec<Value> = INLIST
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(rows.len(), 10);
    for (number, row) in (218..=227).zip(rows) {
        let id = row["id"].as_str().unwrap();
        assert_eq!(id, format!("{number:04}"));
        let base = format!("{SUITE}/{id}.xml");
        let iri = Iri::parse_owned(base.clone()).unwrap();
        let doc = render_xml(row["markup"].as_str().unwrap(), &rewrite);
        let query = render_paths(row["query"].as_str().unwrap(), &rewrite);
        let graph = Store::new().unwrap();
        let config = Config::new(
            iri.clone(),
            NonZeroUsize::new(65_536).unwrap(),
            NonZeroUsize::new(64).unwrap(),
        )
        .with_blank_node_scope(iri);
        read_xml(doc.as_bytes(), &config, async |triple| {
            insert(&graph, &triple);
            Ok::<_, Infallible>(())
        })
        .await
        .unwrap_or_else(|error| panic!("{id}: {error}"));
        assert!(
            matches!(evaluate(&graph, &query, &base), QueryResults::Boolean(true)),
            "{id}"
        );
        if matches!(id, "0226" | "0227") {
            assert_distinct_transition_lists(&graph, &base);
        }
    }
}

fn assert_distinct_transition_lists(store: &Store, base: &str) {
    use std::collections::HashSet;

    let actual: HashSet<_> = store.iter().map(Result::unwrap).collect();
    let outer = NamedNode::new(base).unwrap();
    let inner = NamedNode::new(base.rsplit_once('/').unwrap().0.to_owned() + "/res").unwrap();
    let rdf = |name| {
        NamedNode::new(format!("http://www.w3.org/1999/02/22-rdf-syntax-ns#{name}")).unwrap()
    };
    let value = rdf("value");
    let quad = |subject, predicate, object| Quad {
        subject,
        predicate,
        object,
        graph_name: GraphName::DefaultGraph,
    };
    let mut expected = HashSet::from([quad(
        outer.clone().into(),
        NamedNode::new("http://www.example.org/inlist").unwrap(),
        inner.clone().into(),
    )]);
    let mut heads = HashSet::new();
    for (subject, lexical) in [(outer, "Foo"), (inner, "Bar")] {
        let mut links = actual
            .iter()
            .filter(|quad| quad.subject == subject.clone().into() && quad.predicate == value);
        let link = links.next().expect("one list link for this subject");
        assert_eq!(links.count(), 0);
        let Term::BlankNode(head) = &link.object else {
            panic!("expected a blank list head")
        };
        assert!(
            heads.insert(head.clone()),
            "the two scopes share a list head"
        );
        expected.insert(quad(subject.into(), value.clone(), head.clone().into()));
        expected.insert(quad(
            head.clone().into(),
            rdf("first"),
            Literal::new_simple_literal(lexical).into(),
        ));
        expected.insert(quad(head.clone().into(), rdf("rest"), rdf("nil").into()));
    }
    assert_eq!(actual, expected);
}
