//! HTML+RDFa over a settled HTML5 tree.

mod parse;
mod projection;
mod tree;

pub use parse::read_html;
pub(crate) use projection::XmlProjection;
pub(crate) use tree::HtmlTree;
