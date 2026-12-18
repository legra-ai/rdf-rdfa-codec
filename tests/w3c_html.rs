//! Pinned HTML+RDFa 1.1 and XHTML+RDFa 1.1 qualification.

mod support;

use std::collections::BTreeMap;
use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use oxigraph::io::{RdfFormat, RdfParser};
use oxigraph::model::Term;
use oxigraph::sparql::{QueryResults, SparqlEvaluator};
use oxigraph::store::Store;
use rdf_rdfa_codec::{ByteLimit, Config, Error, HtmlReader, Xhtml1Reader, XhtmlReader};
use regex::Regex;
use serde_json::Value;
use support::{evaluate, insert};

const FIXTURES: &str = include_str!("w3c/html-fixtures.jsonl");
const MANIFEST: &str = include_str!("w3c/manifest.ttl");
const VERSION: &str = "http://rdfa.info/test-suite/test-cases/rdfa1.1";

/// A suite case whose expected result contradicts the specification.
///
/// The harness records the case as `erratum` only when the upstream query
/// fails and the corrected query, which differs only by `replacements`,
/// gives the expected ASK. See `w3c/SOURCE.md` for the evidence.
struct Erratum {
    id: &'static str,
    replacements: &'static [(&'static str, &'static str)],
}

impl Erratum {
    /// RDFa Core 1.1 §7.5 step 11: Exclusive XML Canonicalization orders the
    /// namespace axis before attributes, and only XML namespaces in scope are
    /// declared. The RDFa 1.1 renderer binds `foaf` and `rdf` with `@prefix`,
    /// so they are not XML namespaces. The expected literal is the RDFa 1.0 form.
    const ALL: &'static [Self] = &[Self {
        id: "0198",
        replacements: &[
            (
                r#"<span property=\"foaf:firstName\" xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:foaf=\"http://xmlns.com/foaf/0.1/\" xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">"#,
                r#"<span xmlns=\"http://www.w3.org/1999/xhtml\" property=\"foaf:firstName\">"#,
            ),
            (
                r#"<span property=\"foaf:surname\" xmlns=\"http://www.w3.org/1999/xhtml\" xmlns:foaf=\"http://xmlns.com/foaf/0.1/\" xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">"#,
                r#"<span xmlns=\"http://www.w3.org/1999/xhtml\" property=\"foaf:surname\">"#,
            ),
        ],
    }];

    fn find(id: &str) -> Option<&'static Self> {
        Self::ALL.iter().find(|erratum| erratum.id == id)
    }

    fn correct(&self, query: &str) -> String {
        self.replacements
            .iter()
            .fold(query.to_owned(), |query, (from, to)| {
                assert!(
                    query.contains(from),
                    "erratum {} no longer applies",
                    self.id
                );
                query.replace(from, to)
            })
    }
}

/// One pinned host-language suite of the RDFa test manifest.
#[derive(Clone, Copy)]
enum Suite {
    Html5,
    Xhtml5,
    Xhtml1,
}

impl Suite {
    const fn name(self) -> &'static str {
        match self {
            Self::Html5 => "html5",
            Self::Xhtml5 => "xhtml5",
            Self::Xhtml1 => "xhtml1",
        }
    }

    const fn suffix(self) -> &'static str {
        match self {
            Self::Html5 => "html",
            Self::Xhtml5 | Self::Xhtml1 => "xhtml",
        }
    }

    fn path(self) -> String {
        format!("{VERSION}/{}", self.name())
    }

    fn render_paths(self, source: &str) -> String {
        let rewrite = Regex::new(r"([0-9]{4})\.xhtml").unwrap();
        rewrite
            .replace_all(source, format!("${{1}}.{}", self.suffix()))
            .replace("$TCPATH", &self.path())
    }

    /// The `get_test_content` wrapper of the pinned suite renderer.
    fn render(self, markup: &str) -> String {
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
        let header = header.join("\n");
        let mut attributes = if header.is_empty() {
            String::new()
        } else {
            format!(" {header}")
        };
        if !mappings.is_empty() {
            let mappings: Value = serde_json::from_str(&mappings).unwrap();
            let pairs = mappings
                .as_object()
                .unwrap()
                .iter()
                .map(|(prefix, iri)| format!("{prefix}: {}", iri.as_str().unwrap()))
                .collect::<Vec<_>>()
                .join(" ");
            attributes = format!(" prefix=\"{pairs}\"{attributes}");
        }
        let body = self.render_paths(&body);
        let open = match self {
            Self::Html5 => format!("<!DOCTYPE html>\n<html{attributes}>\n"),
            Self::Xhtml5 => format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html>\n\
                 <html xmlns=\"http://www.w3.org/1999/xhtml\"{attributes}>\n"
            ),
            Self::Xhtml1 => format!(
                "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE html PUBLIC \
                 \"-//W3C//DTD XHTML+RDFa 1.1//EN\" \
                 \"http://www.w3.org/MarkUp/DTD/xhtml-rdfa-2.dtd\">\n\
                 <html xmlns=\"http://www.w3.org/1999/xhtml\" \
                 version=\"XHTML+RDFa 1.1\"{attributes}>\n"
            ),
        };
        format!("{open}{body}</html>")
    }

    async fn read(self, document: &[u8], config: &Config, graph: &Store) -> Result<(), String> {
        macro_rules! load {
            ($reader:expr) => {{
                let mut reader = $reader;
                loop {
                    match reader.next().await {
                        Ok(Some(triple)) => insert(graph, &triple),
                        Ok(None) => break Ok(()),
                        Err(error) => break Err(error),
                    }
                }
            }};
        }
        let result: Result<(), Error> = match self {
            Self::Html5 => load!(HtmlReader::new(document, config)),
            Self::Xhtml5 => load!(XhtmlReader::new(document, config)),
            Self::Xhtml1 => load!(Xhtml1Reader::new(document, config)),
        };
        result.map_err(|error| match error {
            Error::Unsupported(reason) => format!("unsupported: {reason}"),
            Error::Syntax(reason) => format!("syntax: {reason}"),
            Error::Xml(error) => format!("xml: {error}"),
            error => panic!("unexpected harness error: {error}"),
        })
    }

    async fn qualify(self, baseline: &str) {
        let store = Store::new().unwrap();
        store
            .load_from_reader(
                RdfParser::from_format(RdfFormat::Turtle),
                MANIFEST.as_bytes(),
            )
            .unwrap();
        let query = format!(
            r#"
            PREFIX test: <http://www.w3.org/2006/03/test-description#>
            PREFIX rdfatest: <http://rdfa.info/vocabs/rdfa-test#>
            SELECT ?case ?expected ?option WHERE {{
                ?case a test:TestCase; rdfatest:rdfaVersion "rdfa1.1";
                    rdfatest:hostLanguage "{}".
                OPTIONAL {{ ?case test:expectedResults ?expected }}
                OPTIONAL {{ ?case rdfatest:queryParam ?option }}
            }} ORDER BY ?case
            "#,
            self.name()
        );
        let QueryResults::Solutions(rows) = evaluate(&store, &query, &self.path()) else {
            panic!("manifest must return solutions")
        };
        let fixtures: BTreeMap<_, _> = FIXTURES
            .lines()
            .map(|line| {
                let row: Value = serde_json::from_str(line).unwrap();
                (row["id"].as_str().unwrap().to_owned(), row)
            })
            .collect();
        let mut report = String::new();
        for row in rows {
            let row = row.unwrap();
            let Some(Term::NamedNode(case)) = row.get("case") else {
                panic!("case must be named")
            };
            let id = case.as_str().rsplit('/').next().unwrap();
            let fixture = &fixtures[id];
            let expected = match row.get("expected") {
                Some(Term::Literal(value)) => value.value().parse::<bool>().unwrap(),
                None => true,
                _ => panic!("invalid expected ASK for {id}"),
            };
            let result = if row.get("option").is_some() {
                "unsupported-option".to_owned()
            } else {
                self.case(id, fixture, expected).await
            };
            report.push_str(&format!("{id}\t{expected}\t{result}\n"));
        }
        print!("{report}");
        assert_eq!(report, baseline, "{} baseline", self.name());
    }

    async fn case(self, id: &str, fixture: &Value, expected: bool) -> String {
        let document = self.render(fixture["markup"].as_str().unwrap());
        let base = format!("{}/{id}.{}", self.path(), self.suffix());
        let query_text = self.render_paths(fixture["query"].as_str().unwrap());
        let config = Config::new(
            Iri::parse_owned(base.clone()).unwrap(),
            ByteLimit::new(NonZeroUsize::new(1024 * 1024).unwrap()),
            NonZeroUsize::new(128).unwrap(),
        )
        .with_blank_node_scope(Iri::parse_owned(base.clone()).unwrap());
        let graph = Store::new().unwrap();
        if let Err(reason) = self.read(document.as_bytes(), &config, &graph).await {
            return reason;
        }
        let actual = Self::ask(&graph, &query_text, &base);
        if actual == expected {
            return "pass".to_owned();
        }
        match Erratum::find(id) {
            Some(erratum)
                if Self::ask(&graph, &erratum.correct(&query_text), &base) == expected =>
            {
                "erratum".to_owned()
            }
            _ => "wrong-ask".to_owned(),
        }
    }

    fn ask(graph: &Store, query: &str, base: &str) -> bool {
        let query = SparqlEvaluator::new()
            .with_base_iri(base.to_owned())
            .unwrap()
            .parse_query(query)
            .unwrap_or_else(|error| panic!("query for {base}: {error}"));
        let QueryResults::Boolean(actual) = query.on_store(graph).execute().unwrap() else {
            panic!("fixture {base} did not give an ASK result")
        };
        actual
    }
}

#[tokio::test]
async fn qualifies_the_pinned_html5_manifest() {
    Suite::Html5
        .qualify(include_str!("w3c/html5-baseline.tsv"))
        .await;
}

#[tokio::test]
async fn qualifies_the_pinned_xhtml5_manifest() {
    Suite::Xhtml5
        .qualify(include_str!("w3c/xhtml5-baseline.tsv"))
        .await;
}

#[tokio::test]
async fn qualifies_the_pinned_xhtml1_manifest() {
    Suite::Xhtml1
        .qualify(include_str!("w3c/xhtml1-baseline.tsv"))
        .await;
}
