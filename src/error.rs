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
    #[error("active RDFa list mappings exceed the {limit}-entry budget")]
    ListLimit { limit: usize },
    #[error("retained rdfa:Pattern statements exceed the {limit}-byte budget")]
    PatternLimit { limit: usize },
    #[error("an element exceeds the {limit}-attribute budget")]
    AttributeLimit { limit: usize },
    #[error("prefix declarations in scope exceed the budget of {limit}")]
    PrefixLimit { limit: usize },
    /// [`Config::with_declared_prefixes`](crate::Config::with_declared_prefixes)
    /// sets the budget.
    #[error("the kept prefix declarations exceed the {limit}-byte budget")]
    DeclaredPrefixLimit { limit: usize },
    #[error("a base, vocabulary or prefix IRI exceeds the {limit}-byte budget")]
    DeclaredIriLimit { limit: usize },
    #[error("the content before the body exceeds the {limit}-event budget")]
    HeadLimit { limit: usize },
    #[error("the statements of one element exceed the {limit}-byte budget")]
    ElementLimit { limit: usize },
    #[error("the document expands to more than {limit} bytes")]
    ExpansionLimit { limit: u64 },
    /// A statement needs the IRI of a relative reference where no base is
    /// known. Give the document's location to
    /// [`Config::new`](crate::Config::new).
    #[error("relative IRI <{reference}> without a base")]
    RelativeIri {
        /// The reference, with its prefix expanded. It is empty for the
        /// document itself.
        reference: Box<str>,
    },
    #[error("unsupported RDFa construct: {0}")]
    Unsupported(&'static str),
    #[error("invalid XML+RDFa input: {0}")]
    Syntax(&'static str),
    #[error("XML literal canonicalization failed: {0}")]
    XmlLiteral(#[from] RdfXmlCanonicalError),
    #[error("a pending read was cancelled after consuming input; the reader cannot resume")]
    Interrupted,
    #[error("the reader already failed and yields no further statements")]
    Failed,
}

impl Error {
    /// Whether the error is about the document, not about reading it.
    pub(crate) const fn is_in_document(&self) -> bool {
        !matches!(self, Self::Io(_) | Self::Interrupted | Self::Failed)
    }

    /// The failure of the XML tokenizer, or of the source behind it.
    pub(crate) fn of_tokenizer(error: quick_xml::Error) -> Self {
        match error {
            quick_xml::Error::Io(error) => Self::Io(std::io::Error::new(error.kind(), error)),
            error => Self::Xml(error),
        }
    }
}
