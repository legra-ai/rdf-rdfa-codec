//! A namespace-well-formed XML view of a settled HTML tree.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use html5ever::{QualName, ns};
use iri_rfc3987::IriRef;
use tokio::io::{AsyncRead, ReadBuf};

use super::tree::{HtmlAttribute, HtmlTree, NodeData, NodeId};
use crate::terms::xml_char;

const XML: &str = "http://www.w3.org/XML/1998/namespace";
const XMLNS: &str = "http://www.w3.org/2000/xmlns/";

/// The next traversal step of a projection.
#[derive(Clone, Copy)]
enum Step {
    Enter(NodeId),
    Leave(NodeId),
}

/// Serializes the tree on demand, one node at a time.
///
/// bounded: the cursor holds one node's markup; the walk follows parent and
/// sibling links instead of keeping a stack.
pub(crate) struct XmlProjection {
    tree: Arc<HtmlTree>,
    next: Option<Step>,
    pending: Vec<u8>,
    offset: usize,
}

impl XmlProjection {
    pub(crate) fn new(tree: Arc<HtmlTree>) -> Self {
        Self {
            next: tree.first_child(NodeId::DOCUMENT).map(Step::Enter),
            tree,
            pending: Vec::new(),
            offset: 0,
        }
    }

    /// Check that the tree has an XML form and return its length in bytes.
    pub(crate) fn measure(mut self) -> Result<usize, &'static str> {
        let mut length = 0_usize;
        while self.advance()? {
            length = length.saturating_add(self.pending.len());
        }
        Ok(length)
    }

    /// Serialize the next step into `pending`. Returns false at the end.
    fn advance(&mut self) -> Result<bool, &'static str> {
        self.pending.clear();
        self.offset = 0;
        let Some(step) = self.next else {
            return Ok(false);
        };
        let tree = Arc::clone(&self.tree);
        match step {
            Step::Enter(id) => match &tree.node(id).data {
                NodeData::Element {
                    name, attributes, ..
                } => {
                    self.open(id, name, attributes)?;
                    if let Some(child) = tree.first_child(id) {
                        self.next = Some(Step::Enter(child));
                        return Ok(true);
                    }
                    self.close(name);
                }
                NodeData::Text(text) => self.escaped(text, false)?,
                NodeData::Comment(text) => {
                    if !text.contains("--") && !text.ends_with('-') && text.chars().all(xml_char) {
                        self.push(&["<!--", text, "-->"]);
                    }
                }
                NodeData::Document | NodeData::Fragment => {}
            },
            Step::Leave(id) => {
                if let NodeData::Element { name, .. } = &tree.node(id).data {
                    self.close(name);
                }
            }
        }
        let current = match step {
            Step::Enter(id) | Step::Leave(id) => id,
        };
        self.next = match tree.next_sibling(current) {
            Some(sibling) => Some(Step::Enter(sibling)),
            None => tree
                .parent(current)
                .filter(|&parent| parent != NodeId::DOCUMENT)
                .map(Step::Leave),
        };
        Ok(true)
    }

    fn open(
        &mut self,
        id: NodeId,
        name: &QualName,
        attributes: &[HtmlAttribute],
    ) -> Result<(), &'static str> {
        if !xsd_datatypes::Xml11Name::ncname(&name.local) {
            return Err("HTML element name has no XML form");
        }
        self.push(&["<", &name.local]);
        let parent_namespace =
            self.tree
                .parent(id)
                .and_then(|parent| match &self.tree.node(parent).data {
                    NodeData::Element { name, .. } => Some(&name.ns),
                    _ => None,
                });
        if parent_namespace != Some(&name.ns) {
            self.push(&[" xmlns=\""]);
            self.escaped(&name.ns, true)?;
            self.push(&["\""]);
        }
        for attribute in attributes {
            let Some(xml_name) = XmlAttributeName::of(attribute) else {
                continue;
            };
            self.push(&[" ", xml_name.as_str(), "=\""]);
            self.escaped(&attribute.value, true)?;
            self.push(&["\""]);
        }
        self.push(&[">"]);
        Ok(())
    }

    fn close(&mut self, name: &QualName) {
        self.push(&["</", &name.local, ">"]);
    }

    fn push(&mut self, pieces: &[&str]) {
        for piece in pieces {
            self.pending.extend_from_slice(piece.as_bytes());
        }
    }

    fn escaped(&mut self, text: &str, attribute: bool) -> Result<(), &'static str> {
        for c in text.chars() {
            let escape = match c {
                '&' => "&amp;",
                '<' => "&lt;",
                '>' => "&gt;",
                '"' if attribute => "&quot;",
                '\t' if attribute => "&#9;",
                '\n' if attribute => "&#10;",
                '\r' => "&#13;",
                c if xml_char(c) => {
                    self.pending
                        .extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    continue;
                }
                _ => return Err("HTML character has no XML form"),
            };
            self.pending.extend_from_slice(escape.as_bytes());
        }
        Ok(())
    }
}

/// The XML spelling of an HTML attribute, when it has one.
struct XmlAttributeName(String);

impl XmlAttributeName {
    fn of(attribute: &HtmlAttribute) -> Option<Self> {
        let local: &str = &attribute.name.local;
        let name = if attribute.name.ns == ns!() {
            match local.split_once(':') {
                None if local == "xmlns" => return None,
                None => local.to_owned(),
                Some(("xmlns", prefix)) => Self::binding(prefix, &attribute.value)?,
                Some(("xml", "lang")) => "xml:lang".to_owned(),
                Some(_) => return None,
            }
        } else if &*attribute.name.ns == XML {
            format!("xml:{local}")
        } else if &*attribute.name.ns == XMLNS && local != "xmlns" {
            Self::binding(local, &attribute.value)?
        } else {
            return None;
        };
        let qualified =
            name.split(':').count() <= 2 && name.split(':').all(xsd_datatypes::Xml11Name::ncname);
        qualified.then_some(Self(name))
    }

    /// A namespace binding that XML accepts, or none.
    fn binding(prefix: &str, value: &str) -> Option<String> {
        let valid = xsd_datatypes::Xml11Name::ncname(prefix)
            && !matches!(prefix, "xml" | "xmlns")
            && !matches!(value, XML | XMLNS)
            && IriRef::parse(value).is_ok();
        valid.then(|| format!("xmlns:{prefix}"))
    }

    fn as_str(&self) -> &str {
        &self.0
    }
}

impl AsyncRead for XmlProjection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        while this.offset == this.pending.len() {
            match this.advance() {
                Ok(true) => {}
                Ok(false) => return Poll::Ready(Ok(())),
                Err(reason) => return Poll::Ready(Err(io::Error::other(reason))),
            }
        }
        let available = &this.pending[this.offset..];
        let count = available.len().min(buffer.remaining());
        buffer.put_slice(&available[..count]);
        this.offset += count;
        Poll::Ready(Ok(()))
    }
}
