//! A node-bounded arena that receives the settled HTML5 tree.

use std::borrow::Cow;
use std::cell::{Cell, Ref, RefCell};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::StrTendril;
use html5ever::{Attribute, QualName};

/// The index of one node in an [`HtmlTree`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodeId(usize);

impl NodeId {
    pub(crate) const DOCUMENT: Self = Self(0);
}

/// The content of one settled node.
pub(crate) enum NodeData {
    Document,
    Fragment,
    Element {
        name: QualName,
        attributes: Vec<HtmlAttribute>,
        template: Option<NodeId>,
    },
    Text(String),
    Comment(String),
}

/// One attribute with an owned value.
pub(crate) struct HtmlAttribute {
    pub(crate) name: QualName,
    pub(crate) value: String,
}

impl From<Attribute> for HtmlAttribute {
    fn from(attribute: Attribute) -> Self {
        Self {
            name: attribute.name,
            value: attribute.value.to_string(),
        }
    }
}

/// One node with its links to parent and siblings.
pub(crate) struct Node {
    parent: Option<NodeId>,
    first_child: Option<NodeId>,
    last_child: Option<NodeId>,
    previous: Option<NodeId>,
    next: Option<NodeId>,
    pub(crate) data: NodeData,
}

/// The settled document tree.
///
/// bounded: one entry per created node, refused past the configured
/// [`crate::NodeLimit`]; text and attribute bytes come from the bounded input.
pub(crate) struct HtmlTree {
    nodes: Vec<Node>,
}

impl HtmlTree {
    pub(crate) fn len(&self) -> usize {
        self.nodes.len()
    }

    pub(crate) fn node(&self, id: NodeId) -> &Node {
        &self.nodes[id.0]
    }

    pub(crate) fn first_child(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).first_child
    }

    pub(crate) fn next_sibling(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).next
    }

    pub(crate) fn parent(&self, id: NodeId) -> Option<NodeId> {
        self.node(id).parent
    }

    /// Nodes of the document in tree order, without template contents.
    pub(crate) fn descendants(&self) -> impl Iterator<Item = NodeId> + '_ {
        let mut next = self.first_child(NodeId::DOCUMENT);
        std::iter::from_fn(move || {
            let current = next?;
            next = self.first_child(current).or_else(|| {
                let mut ancestor = Some(current);
                while let Some(node) = ancestor {
                    if let Some(sibling) = self.next_sibling(node) {
                        return Some(sibling);
                    }
                    ancestor = self.parent(node).filter(|&id| id != NodeId::DOCUMENT);
                }
                None
            });
            Some(current)
        })
    }
}

/// The html5ever sink that builds an [`HtmlTree`] and counts its nodes.
pub(crate) struct TreeBuilder {
    nodes: RefCell<Vec<Node>>,
    limit: usize,
    exceeded: Cell<bool>,
}

impl TreeBuilder {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            nodes: RefCell::new(vec![Node::new(NodeData::Document)]),
            limit,
            exceeded: Cell::new(false),
        }
    }

    /// Whether the tree has grown past its node limit.
    pub(crate) fn exceeded(&self) -> bool {
        self.exceeded.get()
    }

    fn create(&self, data: NodeData) -> NodeId {
        let mut nodes = self.nodes.borrow_mut();
        if nodes.len() > self.limit {
            self.exceeded.set(true);
        }
        nodes.push(Node::new(data));
        NodeId(nodes.len() - 1)
    }

    fn unlink(&self, id: NodeId) {
        let mut nodes = self.nodes.borrow_mut();
        let Node {
            parent,
            previous,
            next,
            ..
        } = nodes[id.0];
        let Some(parent) = parent else {
            return;
        };
        match previous {
            Some(previous) => nodes[previous.0].next = next,
            None => nodes[parent.0].first_child = next,
        }
        match next {
            Some(next) => nodes[next.0].previous = previous,
            None => nodes[parent.0].last_child = previous,
        }
        let node = &mut nodes[id.0];
        node.parent = None;
        node.previous = None;
        node.next = None;
    }

    fn link(&self, parent: NodeId, child: NodeId, before: Option<NodeId>) {
        self.unlink(child);
        let mut nodes = self.nodes.borrow_mut();
        let previous = match before {
            Some(sibling) => nodes[sibling.0].previous,
            None => nodes[parent.0].last_child,
        };
        let node = &mut nodes[child.0];
        node.parent = Some(parent);
        node.previous = previous;
        node.next = before;
        match previous {
            Some(previous) => nodes[previous.0].next = Some(child),
            None => nodes[parent.0].first_child = Some(child),
        }
        match before {
            Some(sibling) => nodes[sibling.0].previous = Some(child),
            None => nodes[parent.0].last_child = Some(child),
        }
    }

    /// Insert under `parent` before `before`, merging adjacent text.
    fn insert(&self, parent: NodeId, before: Option<NodeId>, child: NodeOrText<NodeId>) {
        let child = match child {
            NodeOrText::AppendNode(node) => node,
            NodeOrText::AppendText(text) => {
                let adjacent = {
                    let nodes = self.nodes.borrow();
                    match before {
                        Some(sibling) => nodes[sibling.0].previous,
                        None => nodes[parent.0].last_child,
                    }
                };
                if let Some(adjacent) = adjacent
                    && let NodeData::Text(existing) = &mut self.nodes.borrow_mut()[adjacent.0].data
                {
                    existing.push_str(&text);
                    return;
                }
                self.create(NodeData::Text(text.to_string()))
            }
        };
        self.link(parent, child, before);
    }
}

impl Node {
    const fn new(data: NodeData) -> Self {
        Self {
            parent: None,
            first_child: None,
            last_child: None,
            previous: None,
            next: None,
            data,
        }
    }
}

impl TreeSink for TreeBuilder {
    type Handle = NodeId;
    type Output = HtmlTree;
    type ElemName<'a> = Ref<'a, QualName>;

    fn finish(self) -> HtmlTree {
        HtmlTree {
            nodes: self.nodes.into_inner(),
        }
    }

    // HTML parse errors are recoverable by construction of the tree.
    fn parse_error(&self, _message: Cow<'static, str>) {}

    fn get_document(&self) -> NodeId {
        NodeId::DOCUMENT
    }

    fn elem_name<'a>(&'a self, target: &'a NodeId) -> Ref<'a, QualName> {
        Ref::map(self.nodes.borrow(), |nodes| match &nodes[target.0].data {
            NodeData::Element { name, .. } => name,
            _ => panic!("html5ever asks only for element names"),
        })
    }

    fn create_element(
        &self,
        name: QualName,
        attributes: Vec<Attribute>,
        flags: ElementFlags,
    ) -> NodeId {
        let template = flags.template.then(|| self.create(NodeData::Fragment));
        self.create(NodeData::Element {
            name,
            attributes: attributes.into_iter().map(HtmlAttribute::from).collect(),
            template,
        })
    }

    fn create_comment(&self, text: StrTendril) -> NodeId {
        self.create(NodeData::Comment(text.to_string()))
    }

    fn create_pi(&self, _target: StrTendril, data: StrTendril) -> NodeId {
        // HTML has no processing instructions; keep the node count exact.
        self.create(NodeData::Comment(data.to_string()))
    }

    fn append(&self, parent: &NodeId, child: NodeOrText<NodeId>) {
        self.insert(*parent, None, child);
    }

    fn append_based_on_parent_node(
        &self,
        element: &NodeId,
        previous: &NodeId,
        child: NodeOrText<NodeId>,
    ) {
        let parent = self.nodes.borrow()[element.0].parent;
        match parent {
            Some(parent) => self.insert(parent, Some(*element), child),
            None => self.insert(*previous, None, child),
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &NodeId) -> NodeId {
        match &self.nodes.borrow()[target.0].data {
            NodeData::Element {
                template: Some(contents),
                ..
            } => *contents,
            _ => panic!("html5ever asks only for template contents"),
        }
    }

    fn same_node(&self, x: &NodeId, y: &NodeId) -> bool {
        x == y
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &NodeId, child: NodeOrText<NodeId>) {
        let parent = self.nodes.borrow()[sibling.0]
            .parent
            .expect("html5ever inserts only before attached siblings");
        self.insert(parent, Some(*sibling), child);
    }

    fn add_attrs_if_missing(&self, target: &NodeId, attributes: Vec<Attribute>) {
        let mut nodes = self.nodes.borrow_mut();
        let NodeData::Element {
            attributes: existing,
            ..
        } = &mut nodes[target.0].data
        else {
            return;
        };
        for attribute in attributes {
            if !existing.iter().any(|known| known.name == attribute.name) {
                existing.push(attribute.into());
            }
        }
    }

    fn remove_from_parent(&self, target: &NodeId) {
        self.unlink(*target);
    }

    fn reparent_children(&self, node: &NodeId, new_parent: &NodeId) {
        loop {
            let first = self.nodes.borrow()[node.0].first_child;
            let Some(child) = first else {
                return;
            };
            self.link(*new_parent, child, None);
        }
    }
}
