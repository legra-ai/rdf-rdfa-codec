//! `RDFa` in web pages for a program that takes any ontology format.

use std::num::NonZeroUsize;

use owl_structural_model::{
    DocumentBytes, DocumentSyntax, FormatError, FormatInput, PassedOver, TripleFormat, TripleReader,
};
use rdf_reasoning::RdfXmlCanonicalError;
use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, BufReader};

use crate::{ByteLimit, Config, EncodingError, Error, HtmlReader, XhtmlReader};

/// Reads the triples of `RDFa` in web pages, for a loader or a tool that takes
/// any [`TripleFormat`]: XHTML if the name of the page ends in `.xhtml`, and
/// HTML otherwise.
///
/// JSON-LD in the page is not `RDFa`; [`PassedOver`] says how many scripts with
/// it there were.
///
/// A blank node is scoped to its page, and a relative IRI is resolved against
/// the page's location. The page has at most as many bytes as the caller lets a
/// codec hold ([`FormatInput::held_bytes`]), and its elements nest at most 512
/// deep, as in browsers; the other limits are those of [`Config::new`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RdfaFormat;

/// The triples of one web page.
pub struct RdfaTriples<R>(Page<BufReader<R>>);

/// The reader of a page, boxed because its state is large.
enum Page<R> {
    Html(Box<HtmlReader<R>>),
    Xhtml(Box<XhtmlReader<R>>),
}

impl RdfaFormat {
    const DEPTH: NonZeroUsize = NonZeroUsize::new(512).expect("512 is not zero");
    const XHTML: &str = ".xhtml";

    fn is_xhtml(location: &str) -> bool {
        location
            .len()
            .checked_sub(Self::XHTML.len())
            .and_then(|start| location.get(start..))
            .is_some_and(|end| end.eq_ignore_ascii_case(Self::XHTML))
    }
}

impl TripleFormat for RdfaFormat {
    type Triples<S>
        = RdfaTriples<S::Reader>
    where
        S: DocumentBytes + 'static;

    fn reads(&self, syntax: DocumentSyntax) -> bool {
        syntax == DocumentSyntax::Rdfa
    }

    async fn triples<S: DocumentBytes + 'static>(
        &self,
        input: &mut FormatInput<'_, S>,
    ) -> Result<Self::Triples<S>, FormatError> {
        let iri = input.location().iri().clone();
        let is_xhtml = Self::is_xhtml(iri.as_str());
        let config = Config::new(iri.clone(), ByteLimit::new(input.held_bytes()), Self::DEPTH)
            .with_blank_node_scope(iri);
        let bytes = BufReader::new(input.read().await?);
        Ok(RdfaTriples(if is_xhtml {
            Page::Xhtml(Box::new(XhtmlReader::new(bytes, &config)))
        } else {
            Page::Html(Box::new(HtmlReader::new(bytes, &config)))
        }))
    }
}

impl<R: AsyncRead + Send + Unpin> TripleReader for RdfaTriples<R> {
    async fn next_triple(&mut self) -> Result<Option<Triple>, FormatError> {
        let (triple, position) = match &mut self.0 {
            Page::Html(reader) => (reader.next().await, reader.error_position()),
            Page::Xhtml(reader) => (reader.next().await, reader.error_position()),
        };
        triple.map_err(|error| error.into_format_error().at(position))
    }

    fn passed_over(&self) -> PassedOver {
        let scripts = match &self.0 {
            Page::Html(reader) => reader.json_ld_scripts(),
            Page::Xhtml(reader) => reader.json_ld_scripts(),
        };
        PassedOver::NOTHING.with_json_ld_scripts(scripts.count())
    }
}

impl Error {
    fn into_format_error(self) -> FormatError {
        match self {
            Self::Io(error) => FormatError::read_failed(error),
            Self::InputLimit { .. }
            | Self::DepthLimit { .. }
            | Self::ListLimit { .. }
            | Self::PatternLimit { .. }
            | Self::AttributeLimit { .. }
            | Self::PrefixLimit { .. }
            | Self::DeclaredPrefixLimit { .. }
            | Self::DeclaredIriLimit { .. }
            | Self::HeadLimit { .. }
            | Self::ElementLimit { .. }
            | Self::ExpansionLimit { .. }
            | Self::EntityDepthLimit { .. }
            | Self::Encoding(EncodingError::DeclarationLimit { .. })
            | Self::XmlLiteral(
                RdfXmlCanonicalError::InputTooLarge
                | RdfXmlCanonicalError::TooDeep
                | RdfXmlCanonicalError::TooManyNodes
                | RdfXmlCanonicalError::OutputTooLarge,
            ) => FormatError::limit(self),
            Self::Encoding(_)
            | Self::Xml(_)
            | Self::ExternalEntity { .. }
            | Self::ExternalSubset
            | Self::RelativeIri { .. }
            | Self::Unsupported(_)
            | Self::Syntax(_)
            | Self::XmlLiteral(
                RdfXmlCanonicalError::InvalidXml10 | RdfXmlCanonicalError::RelativeNamespace,
            )
            | Self::Interrupted
            | Self::Failed => FormatError::decode(self),
        }
    }
}

impl<R> std::fmt::Debug for RdfaTriples<R> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RdfaTriples")
            .finish_non_exhaustive()
    }
}
