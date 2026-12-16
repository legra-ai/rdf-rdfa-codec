//! Terminal reader failures.

use rdf_reasoning::RdfXmlCanonicalError;

/// A terminal input, extraction, or sink failure.
#[derive(Debug, thiserror::Error)]
pub enum Error<E> {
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
    #[error("triple consumer rejected a statement")]
    Sink(E),
    #[error("XML literal canonicalization failed: {0}")]
    XmlLiteral(#[from] RdfXmlCanonicalError),
}

impl<E> Error<E> {
    /// Replace a sink failure, keeping every other failure.
    pub(crate) fn flatten_sink<G>(self, sink: impl FnOnce(E) -> Error<G>) -> Error<G> {
        match self {
            Self::Sink(error) => sink(error),
            Self::Xml(error) => Error::Xml(error),
            Self::Io(error) => Error::Io(error),
            Self::InputLimit { limit } => Error::InputLimit { limit },
            Self::DepthLimit { limit } => Error::DepthLimit { limit },
            Self::NodeLimit { limit } => Error::NodeLimit { limit },
            Self::ListLimit { limit } => Error::ListLimit { limit },
            Self::PatternLimit { limit } => Error::PatternLimit { limit },
            Self::Unsupported(reason) => Error::Unsupported(reason),
            Self::Syntax(reason) => Error::Syntax(reason),
            Self::XmlLiteral(error) => Error::XmlLiteral(error),
        }
    }
}
