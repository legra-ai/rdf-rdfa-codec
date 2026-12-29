//! Identities for the blank nodes of a page.

use iri_rfc3987::Iri;
use rdf_structural_model::{BlankNodeId, BlankNodeLabel};

/// A blank node of a page. Its label follows from it alone, so nothing is
/// kept to tell nodes apart.
pub(crate) enum PageNode<'a> {
    /// The page calls it `_:name`. The name is empty for the node `_:`.
    Named(&'a str),
    /// The resource without a name of the element whose start ends here.
    Element(u64),
    /// The list cell with this number.
    ListCell(u64),
}

impl PageNode<'_> {
    pub(crate) fn identity(&self, scope: &Iri<String>) -> BlankNodeId {
        let label = match *self {
            Self::Named(name) => BlankNodeLabel::Document(name),
            // Elements have the even numbers and list cells the odd ones. No
            // page has 2^63 bytes, and each cell takes some of them.
            Self::Element(end) => BlankNodeLabel::Anonymous(2 * end),
            Self::ListCell(index) => BlankNodeLabel::Anonymous(2 * index + 1),
        };
        BlankNodeId::try_new(scope.clone(), label.to_string()).expect("no label is empty")
    }
}
