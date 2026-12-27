//! Terminal reader failures.

use rdf_reasoning::RdfXmlCanonicalError;
use xml_input::{DoctypeError, EncodingError};

/// A terminal input, or extraction failure.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The characters of an XML document cannot be read.
    #[error(transparent)]
    Encoding(#[from] EncodingError),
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
    /// The document uses an entity that is not in it.
    #[error("XML entity {name} is external, and nothing external is ever fetched")]
    ExternalEntity {
        /// The name of the entity.
        name: String,
    },
    /// The document uses an entity that it does not declare itself. Its
    /// DOCTYPE names an external DTD or refers to a parameter entity, which
    /// may declare it.
    #[error("undeclared XML entity: the external DTD and parameter entities were not read")]
    ExternalSubset,
    #[error("XML entity references nest deeper than {limit}")]
    EntityDepthLimit {
        /// The deepest nesting that is read.
        limit: usize,
    },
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

    /// Whether the error is about the document as a whole: its encoding is not
    /// one that can be read, however much of it was read to see that.
    pub(crate) const fn is_at_start(&self) -> bool {
        matches!(
            self,
            Self::Encoding(
                EncodingError::Unsupported { .. }
                    | EncodingError::Contradiction { .. }
                    | EncodingError::NoByteOrderMark
                    | EncodingError::DeclarationLimit { .. }
            )
        )
    }

    /// The failure of the XML tokenizer, or of the source behind it.
    pub(crate) fn of_tokenizer(error: quick_xml::Error) -> Self {
        match error {
            quick_xml::Error::Io(error) => Self::Io(std::io::Error::new(error.kind(), error)),
            error => Self::Xml(error),
        }
    }
}

impl From<DoctypeError> for Error {
    fn from(error: DoctypeError) -> Self {
        match error {
            DoctypeError::Syntax(message) => Self::Syntax(message),
            DoctypeError::Unsupported(message) => Self::Unsupported(message),
            DoctypeError::ExternalEntity { name } => Self::ExternalEntity { name },
            DoctypeError::ExternalSubset => Self::ExternalSubset,
            DoctypeError::DepthLimit { limit } => Self::EntityDepthLimit { limit },
            DoctypeError::ExpansionLimit { limit } | DoctypeError::TagLimit { limit } => {
                Self::ExpansionLimit {
                    limit: limit as u64,
                }
            }
        }
    }
}
