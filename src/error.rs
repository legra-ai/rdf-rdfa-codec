//! Terminal reader failures.

use rdf_reasoning::RdfXmlCanonicalError;

/// A terminal input, or extraction failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("XML parsing failed: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("input reading failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("document exceeds the {limit}-byte input budget")]
    InputLimit { limit: usize },
    #[error("document exceeds the {limit}-element depth budget")]
    DepthLimit { limit: usize },
    #[error("HTML document exceeds the {limit}-node tree budget")]
    NodeLimit { limit: usize },
    #[error("active RDFa list mappings exceed the {limit}-entry budget")]
    ListLimit { limit: usize },
    #[error("retained rdfa:Pattern statements exceed the {limit}-byte budget")]
    PatternLimit { limit: usize },
    #[error("unsupported RDFa construct: {0}")]
    Unsupported(&'static str),
    #[error("invalid XML+RDFa input: {0}")]
    Syntax(&'static str),
    #[error("XML literal canonicalization failed: {0}")]
    XmlLiteral(#[from] RdfXmlCanonicalError),
}
