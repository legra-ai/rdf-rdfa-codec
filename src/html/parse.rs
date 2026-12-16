//! The HTML5 tree-building front end.

use std::sync::Arc;

use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, local_name, ns, parse_document};
use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, AsyncReadExt};

use super::projection::XmlProjection;
use super::tree::{HtmlTree, NodeData, TreeBuilder};
use crate::copy::PatternCopier;
use crate::document::based;
use crate::extraction::Extraction;
use crate::host::Host;
use crate::xml_reader::XmlEvents;
use crate::{ByteLimit, Config, Error, NodeLimit};

/// Input is read and fed to the tree builder in slices of this size, so the
/// node limit is checked at least this often.
const FEED: usize = 8192;

/// Where an HTML document's extraction stands.
enum Phase<R> {
    /// The tree has not been built yet.
    Tree { source: R, config: Box<Config> },
    /// Statements are being pulled from the settled tree.
    Body(Box<Extraction<XmlProjection>>),
    /// The document failed before extraction began.
    Failed,
}

/// Pulls statements from one HTML+RDFa 1.1 document.
///
/// The HTML5 tree builder settles the whole document before RDFa
/// processing, because foster parenting, the adoption agency and late
/// `<html>`, `<body>` and `<base>` tags change nodes that were already
/// closed. The source is read in 8 KiB slices into the tree builder; the
/// input is never held as bytes. The byte limit bounds the input and the
/// node limit bounds the settled tree; only one document is held. An error
/// ends the document.
pub struct HtmlReader<R> {
    phase: Phase<R>,
}

impl<R: AsyncRead + Unpin> HtmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self {
            phase: Phase::Tree {
                source,
                config: Box::new(config.clone()),
            },
        }
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        if matches!(self.phase, Phase::Tree { .. }) {
            let Phase::Tree { source, config } = std::mem::replace(&mut self.phase, Phase::Failed)
            else {
                unreachable!("phase checked above");
            };
            self.phase = Phase::Body(Box::new(Self::begin(source, &config).await?));
        }
        match &mut self.phase {
            Phase::Body(extraction) => extraction.next().await,
            Phase::Tree { .. } | Phase::Failed => Ok(None),
        }
    }

    async fn begin(source: R, config: &Config) -> Result<Extraction<XmlProjection>, Error> {
        let tree = Arc::new(HtmlTree::parse(source, config.max_bytes, config.max_nodes).await?);
        let length = XmlProjection::new(Arc::clone(&tree))
            .measure()
            .map_err(Error::Unsupported)?;
        let length = ByteLimit::new(length.max(1).try_into().expect("length is nonzero"));
        let based_config = based(config, tree.base().as_deref(), length)?;
        let events = XmlEvents::new(XmlProjection::new(tree), based_config, Host::Html);
        let copier = PatternCopier::new(config.max_bytes.get());
        Ok(Extraction::with_copier(events, Some(copier)))
    }
}

impl HtmlTree {
    /// Build the settled tree of one document within the byte and node limits.
    async fn parse<R: AsyncRead + Unpin>(
        mut source: R,
        bytes: ByteLimit,
        nodes: NodeLimit,
    ) -> Result<Self, Error> {
        let mut parser =
            parse_document(TreeBuilder::new(nodes.get()), ParseOpts::default()).from_utf8();
        // bounded: one input slice at a time.
        let mut chunk = [0_u8; FEED];
        let mut total = 0_usize;
        loop {
            let read = source.read(&mut chunk).await?;
            if read == 0 {
                break;
            }
            total = total.saturating_add(read);
            if total > bytes.get() {
                return Err(Error::InputLimit { limit: bytes.get() });
            }
            parser.process(chunk[..read].into());
            if parser.inner_sink.tokenizer.sink.sink.exceeded() {
                return Err(Error::NodeLimit { limit: nodes.get() });
            }
        }
        let tree = parser.finish();
        if tree.len() > nodes.get() {
            return Err(Error::NodeLimit { limit: nodes.get() });
        }
        Ok(tree)
    }

    /// The `href` of the first `<base>` element in tree order.
    fn base(&self) -> Option<String> {
        self.descendants().find_map(|id| match &self.node(id).data {
            NodeData::Element {
                name, attributes, ..
            } if name.ns == ns!(html) && name.local == local_name!("base") => attributes
                .iter()
                .find(|attribute| {
                    attribute.name.ns == ns!() && attribute.name.local == local_name!("href")
                })
                .map(|attribute| attribute.value.clone()),
            _ => None,
        })
    }
}
