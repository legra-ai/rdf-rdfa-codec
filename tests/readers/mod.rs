//! Every reader of the crate behind one type.

#![allow(dead_code, reason = "each test binary uses a part")]

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{
    ByteLimit, Config, Error, HtmlReader, ReaderBuffers, Xhtml1Reader, XhtmlReader, XmlReader,
};
use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

/// A document of `name`, with its own base and blank node scope.
pub fn config(name: &str) -> Config {
    let iri = |value: String| Iri::parse_owned(value).unwrap();
    Config::new(
        iri(format!("https://{name}.example/dir/doc")),
        ByteLimit::new(NonZeroUsize::new(4 << 20).unwrap()),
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
    Xml(XmlReader<R>),
    Html(HtmlReader<R>),
    Xhtml(XhtmlReader<R>),
    Xhtml1(Xhtml1Reader<R>),
}

/// The statements of a document and how reading it ended.
#[derive(Debug, PartialEq)]
pub struct Reading {
    pub triples: Vec<Triple>,
    pub end: String,
}

impl<R: AsyncRead + Unpin> AnyReader<R> {
    pub fn with_buffers(host: Host, source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        match host {
            Host::Xml => Self::Xml(XmlReader::with_buffers(source, config, buffers)),
            Host::Html => Self::Html(HtmlReader::with_buffers(source, config, buffers)),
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
}
