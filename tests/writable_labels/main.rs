//! The labels of blank nodes can be written in every RDF syntax.

mod syntaxes;

#[path = "../readers/mod.rs"]
mod readers;

use std::collections::{BTreeSet, HashMap};

use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, Subject, Term, Triple};
use readers::{AnyReader, Host, config};
use syntaxes::Written;

/// Resources without a name, a list and the empty reference, together with
/// labels of the page. Some of those look like the labels that the reader
/// makes, and they come last. Others are no label in Turtle or in RDF/XML.
const PAGE: &str = r##"<html xmlns="http://www.w3.org/1999/xhtml">
<head><title>t</title></head>
<body vocab="http://example.org/" prefix="ex: http://example.org/">
<p about="ex:s" rel="ex:knows"><b typeof="ex:Person">One</b></p>
<p about="ex:s" rel="ex:knows"><b typeof="ex:Person">Two</b></p>
<p about="ex:s"><b property="ex:list" inlist="">a</b><b property="ex:list" inlist="">b</b></p>
<p about="_:" property="ex:name">Empty</p>
<p about="_:plain" property="ex:name">Plain</p>
<p about="_:é.b-c" property="ex:name">Letters</p>
<p about="_:1" property="ex:name">Digit</p>
<p about="_:a." property="ex:name">Dot</p>
<p about="_:-a" property="ex:name">Hyphen</p>
<p about="_:a/b" property="ex:name">Slash</p>
<p about="_:a:b" property="ex:name">Colon</p>
<p about="_:a%20b" property="ex:name">Percent</p>
MADE
</body></html>"##;

/// The labels in [`PAGE`], and those of the page that look like made ones.
struct Page {
    text: String,
    nodes: usize,
}

impl Page {
    /// The nodes of [`PAGE`]: two people, two list cells and nine labels.
    const NODES: usize = 13;

    fn with(labels: &BTreeSet<String>) -> Self {
        let line = |label| format!("<p about=\"_:{label}\" property=\"ex:name\">Same</p>\n");
        Self {
            text: PAGE.replace("MADE", &labels.iter().map(line).collect::<String>()),
            nodes: Self::NODES + labels.len(),
        }
    }

    async fn read(&self, host: Host) -> Written {
        let config = config("page");
        let mut reader = AnyReader::from_text(host, &self.text, &config);
        let mut triples = Vec::new();
        while let Some(triple) = reader.next().await.unwrap() {
            triples.push(triple);
        }
        Written {
            scope: Iri::parse_owned("urn:scope:page".to_owned()).unwrap(),
            triples,
        }
    }
}

fn blanks(triple: &Triple) -> impl Iterator<Item = &BlankNodeId> {
    let subject = match triple.subject() {
        Subject::BlankNode(blank) => Some(blank),
        _ => None,
    };
    let object = match triple.object() {
        Term::BlankNode(blank) => Some(blank),
        _ => None,
    };
    subject.into_iter().chain(object)
}

fn labels(triples: &[Triple]) -> BTreeSet<String> {
    let blanks = triples.iter().flat_map(blanks);
    blanks.map(|blank| blank.label().to_owned()).collect()
}

/// The statements with their blank nodes numbered in order of appearance.
fn numbered(triples: &[Triple]) -> Vec<String> {
    let mut numbers = HashMap::new();
    let text = |triple: &Triple| {
        let nodes: Vec<usize> = blanks(triple)
            .map(|blank| {
                let next = numbers.len();
                *numbers.entry(blank.label().to_owned()).or_insert(next)
            })
            .collect();
        let subject = match triple.subject() {
            Subject::Iri(iri) => iri.as_str(),
            _ => "_",
        };
        let object = match triple.object() {
            Term::Iri(iri) => iri.as_str(),
            Term::Literal(literal) => literal.lexical(),
            _ => "_",
        };
        format!("{subject} {} {object} {nodes:?}", triple.predicate())
    };
    triples.iter().map(text).collect()
}

/// The labels that the reader makes for [`PAGE`], and the labels it makes
/// for a page that has those as its own.
async fn pages(host: Host) -> [Page; 3] {
    let plain = Page::with(&BTreeSet::new());
    // Only what a page can spell.
    let spelled = |labels: BTreeSet<String>| -> BTreeSet<String> {
        let own = ["plain", "é.b-c"];
        let can = |label: &String| !label.contains(' ') && !own.contains(&label.as_str());
        labels.into_iter().filter(can).collect()
    };
    let made = spelled(labels(&plain.read(host).await.triples));
    let same = Page::with(&made);
    let mut again = spelled(labels(&same.read(host).await.triples));
    again.extend(made);
    [plain, same, Page::with(&again)]
}

#[tokio::test]
async fn every_syntax_gives_back_what_was_read() {
    for host in Host::ALL {
        for page in pages(host).await {
            let read = page.read(host).await;
            let expected = numbered(&read.triples);
            assert_eq!(numbered(&read.n_triples().await), expected, "{host:?}");
            assert_eq!(numbered(&read.turtle().await), expected, "{host:?}");
            assert_eq!(numbered(&read.trig().await), expected, "{host:?}");
            assert_eq!(numbered(&read.rdf_xml().await), expected, "{host:?}");
            assert_eq!(numbered(&read.json_ld().await), expected, "{host:?}");
        }
    }
}

#[tokio::test]
async fn no_two_nodes_get_the_same_label() {
    for host in Host::ALL {
        for page in pages(host).await {
            let read = page.read(host).await;
            assert_eq!(labels(&read.triples).len(), page.nodes, "{host:?}");
        }
    }
}

#[tokio::test]
async fn a_page_gets_the_same_labels_in_every_read() {
    for host in Host::ALL {
        for page in pages(host).await {
            let first = page.read(host).await;
            assert_eq!(first.triples, page.read(host).await.triples, "{host:?}");
        }
    }
}

#[tokio::test]
async fn a_label_that_can_be_written_stays_as_it_is() {
    let page = Page::with(&BTreeSet::new());
    let labels = labels(&page.read(Host::Html).await.triples);
    assert!(
        labels.contains("plain") && labels.contains("é.b-c"),
        "{labels:?}"
    );
}
