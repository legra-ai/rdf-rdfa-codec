//! The HTML5 tree-building front end.

use html5ever::tendril::TendrilSink;
use html5ever::{ParseOpts, local_name, ns, parse_document};
use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

use super::projection::XmlProjection;
use super::tree::{HtmlTree, NodeData, TreeBuilder};
use crate::document::{based, read_bounded, run};
use crate::host::Host;
use crate::{ByteLimit, Config, Error, NodeLimit};

/// Input is fed to the tree builder in slices of this size, so the node
/// limit is checked at least this often.
const FEED: usize = 8192;

/// Read one HTML+RDFa 1.1 document and await each triple.
///
/// The HTML5 tree builder settles the whole document before RDFa
/// processing, because foster parenting, implied elements and the adoption
/// agency move nodes across subject scopes. The configured byte limit
/// bounds the input and the node limit bounds the settled tree; only one
/// document is held. Errors stop processing. Earlier triples already
/// accepted by the sink remain.
pub async fn read_html<R, F, E>(source: R, config: &Config, mut sink: F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let bytes = read_bounded(source, config.max_bytes).await?;
    let tree = HtmlTree::parse(&bytes, config.max_nodes)?;
    drop(bytes);
    let length = XmlProjection::new(&tree)
        .measure()
        .map_err(Error::Unsupported)?;
    let length = ByteLimit::new(length.max(1).try_into().expect("length is nonzero"));
    let based_config = based(config, tree.base().as_deref(), length)?;
    run(
        &tree,
        &based_config,
        Host::Html,
        config.max_bytes,
        &mut sink,
    )
    .await
}

impl HtmlTree {
    /// Build the settled tree of one document within `limit` nodes.
    fn parse<E>(bytes: &[u8], limit: NodeLimit) -> Result<Self, Error<E>> {
        let mut parser =
            parse_document(TreeBuilder::new(limit.get()), ParseOpts::default()).from_utf8();
        for chunk in bytes.chunks(FEED) {
            parser.process(chunk.into());
            if parser.inner_sink.tokenizer.sink.sink.exceeded() {
                return Err(Error::NodeLimit { limit: limit.get() });
            }
        }
        let tree = parser.finish();
        if tree.len() > limit.get() {
            return Err(Error::NodeLimit { limit: limit.get() });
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
