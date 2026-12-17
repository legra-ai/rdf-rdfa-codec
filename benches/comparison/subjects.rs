use std::hint::black_box;
use std::num::NonZeroUsize;

use graph_rdfa_processor::RdfaGraph;
use iri_rfc3987::Iri;
use oxixml_rdfa::{HostLanguage, RdfaParser};
use rdf_rdfa_codec::{ByteLimit, Config, HtmlReader, XmlReader};
use tokio::runtime::{Builder, Runtime};

use crate::corpus::{Corpus, Host};

/// One RDFa extractor reading one host language.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Subject {
    /// This crate's asynchronous XML+RDFa reader.
    CodecXml,
    /// `oxixml-rdfa` in XML mode.
    OxixmlXml,
    /// This crate's asynchronous HTML+RDFa reader.
    CodecHtml,
    /// `oxixml-rdfa` in HTML5 mode.
    OxixmlHtml,
    /// `rudof_rdfa`, which builds an in-memory graph.
    Rudof,
    /// `graph-rdfa-processor`, which returns N-Triples text.
    GraphRdfa,
}

impl Subject {
    /// Every subject, in report order.
    pub const ALL: [Self; 6] = [
        Self::CodecXml,
        Self::OxixmlXml,
        Self::CodecHtml,
        Self::OxixmlHtml,
        Self::Rudof,
        Self::GraphRdfa,
    ];

    /// Selects one subject by its index in [`Subject::ALL`] from `BENCH_SUBJECT`.
    pub fn from_env() -> Option<Self> {
        let index: usize = std::env::var("BENCH_SUBJECT").ok()?.parse().ok()?;
        Self::ALL.get(index).copied()
    }

    /// The crate (and mode) name used in reports.
    pub fn label(self) -> &'static str {
        match self {
            Self::CodecXml | Self::CodecHtml => "rdf-rdfa-codec",
            Self::OxixmlXml | Self::OxixmlHtml => "oxixml-rdfa",
            Self::Rudof => "rudof_rdfa",
            Self::GraphRdfa => "graph-rdfa-processor",
        }
    }

    /// Whether the subject is this crate.
    pub fn is_ours(self) -> bool {
        matches!(self, Self::CodecXml | Self::CodecHtml)
    }

    /// The host language the subject reads.
    pub fn host(self) -> Host {
        match self {
            Self::CodecXml | Self::OxixmlXml => Host::Xml,
            _ => Host::Html,
        }
    }

    /// Extracts the corpus once and returns the number of triples.
    pub fn run(self, corpus: &Corpus) -> usize {
        let text = corpus.text();
        match self {
            Self::CodecXml => Self::codec_xml(text),
            Self::CodecHtml => Self::codec_html(text),
            Self::OxixmlXml => Self::oxixml(text, HostLanguage::Xml),
            Self::OxixmlHtml => Self::oxixml(text, HostLanguage::Html5),
            Self::Rudof => rudof_rdfa::RdfaParser::new(Corpus::BASE)
                .expect("base IRI is valid")
                .parse(text)
                .expect("rudof_rdfa reads")
                .len(),
            Self::GraphRdfa => RdfaGraph::parse_str(text, Corpus::BASE, None, None)
                .expect("graph-rdfa-processor reads")
                .lines()
                .filter(|line| !line.trim().is_empty())
                .count(),
        }
    }

    /// Asserts that every subject of an operation extracts the same number of
    /// triples, so the comparison is fair.
    pub fn assert_equivalent(xml: &Corpus, html: &Corpus) {
        for subject in Self::ALL {
            let (ours, corpus) = match subject.host() {
                Host::Xml => (Self::CodecXml, xml),
                Host::Html => (Self::CodecHtml, html),
            };
            assert_eq!(
                subject.run(corpus),
                ours.run(corpus),
                "{} disagrees on the {} triple count",
                subject.label(),
                corpus.host().operation(),
            );
        }
    }

    fn runtime() -> Runtime {
        Builder::new_current_thread()
            .build()
            .expect("a current-thread runtime starts")
    }

    fn config(input: &[u8]) -> Config {
        let base = Iri::parse_owned(Corpus::BASE.to_owned()).expect("base IRI is valid");
        let limit = NonZeroUsize::new(input.len()).expect("the corpus is not empty");
        Config::new(
            base.clone(),
            ByteLimit::new(limit),
            NonZeroUsize::new(64).expect("64 is not zero"),
        )
        .with_blank_node_scope(base)
    }

    fn codec_xml(text: &str) -> usize {
        let config = Self::config(text.as_bytes());
        Self::runtime().block_on(async {
            let mut reader = XmlReader::new(text.as_bytes(), &config);
            let mut count = 0;
            while let Some(triple) = reader.next().await.expect("XML+RDFa reads") {
                black_box(triple);
                count += 1;
            }
            count
        })
    }

    fn codec_html(text: &str) -> usize {
        let config = Self::config(text.as_bytes());
        Self::runtime().block_on(async {
            let mut reader = HtmlReader::new(text.as_bytes(), &config);
            let mut count = 0;
            while let Some(triple) = reader.next().await.expect("HTML+RDFa reads") {
                black_box(triple);
                count += 1;
            }
            count
        })
    }

    fn oxixml(text: &str, host: HostLanguage) -> usize {
        RdfaParser::new()
            .with_base_iri(Corpus::BASE)
            .expect("base IRI is valid")
            .with_host_language(host)
            .for_slice(text)
            .fold(0, |count, triple| {
                black_box(triple.expect("oxixml-rdfa reads"));
                count + 1
            })
    }
}
