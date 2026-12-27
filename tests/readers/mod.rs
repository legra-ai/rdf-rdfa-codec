//! Every reader of the crate behind one type.

#![allow(dead_code, reason = "each test binary uses a part")]

pub mod pieces;

use std::num::NonZeroUsize;

use iri_namespace::PrefixLabel;
use iri_rfc3987::{Iri, IriRef};
use rdf_rdfa_codec::{
    ByteLimit, CharacterEncoding, Config, DocumentPosition, Error, HtmlReader, JsonLdScripts,
    ReaderBuffers, Xhtml1Reader, XhtmlReader, XmlReader,
};
use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

/// A document of `name`, with its own base and blank node scope.
pub fn config(name: &str) -> Config {
    limited(name, 4 << 20)
}

/// As [`config`], for a document of at most `bytes`.
pub fn limited(name: &str, bytes: usize) -> Config {
    let iri = |value: String| Iri::parse_owned(value).unwrap();
    Config::new(
        iri(format!("https://{name}.example/dir/doc")),
        ByteLimit::new(NonZeroUsize::new(bytes).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(iri(format!("urn:scope:{name}")))
}

/// The host language a reader accepts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Xml,
    Html,
    Xhtml,
    Xhtml1,
}

impl Host {
    pub const ALL: [Self; 4] = [Self::Xml, Self::Html, Self::Xhtml, Self::Xhtml1];
}

/// A reader of any host language.
pub enum AnyReader<R> {
    Xml(Box<XmlReader<R>>),
    Html(Box<HtmlReader<R>>),
    Xhtml(XhtmlReader<R>),
    Xhtml1(Xhtml1Reader<R>),
}

impl<'a> AnyReader<&'a [u8]> {
    pub fn from_text(host: Host, text: &'a str, config: &Config) -> Self {
        match host {
            Host::Xml => Self::Xml(Box::new(XmlReader::from_text(text, config))),
            Host::Html => Self::Html(Box::new(HtmlReader::from_text(text, config))),
            Host::Xhtml => Self::Xhtml(XhtmlReader::from_text(text, config)),
            Host::Xhtml1 => Self::Xhtml1(Xhtml1Reader::from_text(text, config)),
        }
    }
}

/// The statements of a document, and the error that ended it with its place.
pub type Outcome = (Vec<Triple>, Option<(Error, Option<DocumentPosition>)>);

/// The statements of a document and how reading it ended.
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub triples: Vec<Triple>,
    pub end: String,
}

impl<R: AsyncRead + Unpin> AnyReader<R> {
    pub fn with_buffers(host: Host, source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        match host {
            Host::Xml => Self::Xml(Box::new(XmlReader::with_buffers(source, config, buffers))),
            Host::Html => Self::Html(Box::new(HtmlReader::with_buffers(source, config, buffers))),
            Host::Xhtml => Self::Xhtml(XhtmlReader::with_buffers(source, config, buffers)),
            Host::Xhtml1 => Self::Xhtml1(Xhtml1Reader::with_buffers(source, config, buffers)),
        }
    }

    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        match self {
            Self::Xml(reader) => reader.next().await,
            Self::Html(reader) => reader.next().await,
            Self::Xhtml(reader) => reader.next().await,
            Self::Xhtml1(reader) => reader.next().await,
        }
    }

    pub fn json_ld_scripts(&self) -> JsonLdScripts {
        match self {
            Self::Xml(reader) => reader.json_ld_scripts(),
            Self::Html(reader) => reader.json_ld_scripts(),
            Self::Xhtml(reader) => reader.json_ld_scripts(),
            Self::Xhtml1(reader) => reader.json_ld_scripts(),
        }
    }

    /// The declared prefixes, as text.
    pub fn declared_prefixes(&self) -> Vec<(String, String)> {
        fn text<'a>(
            prefixes: impl Iterator<Item = (&'a PrefixLabel<String>, &'a IriRef<String>)>,
        ) -> Vec<(String, String)> {
            prefixes
                .map(|(label, namespace)| (label.as_str().into(), namespace.as_str().into()))
                .collect()
        }
        match self {
            Self::Xml(reader) => text(reader.declared_prefixes()),
            Self::Html(reader) => text(reader.declared_prefixes()),
            Self::Xhtml(reader) => text(reader.declared_prefixes()),
            Self::Xhtml1(reader) => text(reader.declared_prefixes()),
        }
    }

    pub fn encoding(&self) -> Option<CharacterEncoding> {
        match self {
            Self::Xml(reader) => reader.encoding(),
            Self::Html(reader) => reader.encoding(),
            Self::Xhtml(reader) => reader.encoding(),
            Self::Xhtml1(reader) => reader.encoding(),
        }
    }

    pub fn declared_encoding(&self) -> Option<&str> {
        match self {
            Self::Xml(reader) => reader.declared_encoding(),
            Self::Html(reader) => reader.declared_encoding(),
            Self::Xhtml(reader) => reader.declared_encoding(),
            Self::Xhtml1(reader) => reader.declared_encoding(),
        }
    }

    pub fn error_position(&self) -> Option<DocumentPosition> {
        match self {
            Self::Xml(reader) => reader.error_position(),
            Self::Html(reader) => reader.error_position(),
            Self::Xhtml(reader) => reader.error_position(),
            Self::Xhtml1(reader) => reader.error_position(),
        }
    }

    pub fn into_buffers(self) -> ReaderBuffers {
        match self {
            Self::Xml(reader) => reader.into_buffers(),
            Self::Html(reader) => reader.into_buffers(),
            Self::Xhtml(reader) => reader.into_buffers(),
            Self::Xhtml1(reader) => reader.into_buffers(),
        }
    }

    /// Read a document to its end or first error, in `buffers`.
    pub async fn read_in(
        host: Host,
        source: R,
        config: &Config,
        buffers: ReaderBuffers,
    ) -> (Reading, ReaderBuffers) {
        let mut reader = Self::with_buffers(host, source, config, buffers);
        let mut triples = Vec::new();
        let end = loop {
            match reader.next().await {
                Ok(Some(triple)) => triples.push(triple),
                end => break format!("{end:?}"),
            }
        };
        (Reading { triples, end }, reader.into_buffers())
    }

    /// Read a document in a fresh reader.
    pub async fn read(host: Host, source: R, config: &Config) -> Reading {
        Self::read_in(host, source, config, ReaderBuffers::new())
            .await
            .0
    }

    /// Read a document to its end or first error, and check that the reader
    /// keeps failing after an error.
    pub async fn outcome(host: Host, source: R, config: &Config) -> Outcome {
        let mut reader = Self::with_buffers(host, source, config, ReaderBuffers::new());
        let mut triples = Vec::new();
        loop {
            assert_eq!(reader.error_position(), None);
            match reader.next().await {
                Ok(Some(triple)) => triples.push(triple),
                Ok(None) => {
                    assert!(matches!(reader.next().await, Ok(None)));
                    return (triples, None);
                }
                Err(error) => {
                    let position = reader.error_position();
                    assert!(matches!(reader.next().await, Err(Error::Failed)));
                    assert_eq!(reader.error_position(), position);
                    return (triples, Some((error, position)));
                }
            }
        }
    }
}
