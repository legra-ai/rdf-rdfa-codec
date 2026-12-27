//! The public HTML+RDFa reader.

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use rdf_structural_model::{DatatypeOrigin, DocumentPosition, Triple};
use tokio::io::AsyncRead;
use xml_input::CharacterEncoding;

use super::events::HtmlEvents;
use crate::copy::PatternCopier;
use crate::extraction::Extraction;
use crate::json_ld_scripts::JsonLdScripts;
use crate::{Config, Error, ReaderBuffers};

/// Pulls statements from one HTML+RDFa 1.1 document.
///
/// The document is tokenized incrementally and RDFa statements are emitted
/// as soon as each element's context is known. The source is read on
/// demand, at most one input buffer ahead, only while the caller awaits
/// [`HtmlReader::next`]. Events before the body are held until the base IRI
/// is settled. `rdfa:copy` statements and pattern statements are held back
/// until the document ends. An error ends the document, and
/// [`HtmlReader::error_position`] tells where it could not be read.
///
/// The encoding is found as the HTML standard says: by a byte order mark,
/// else [`Config::with_encoding`], else a `<meta>` in the first 1,024 bytes
/// of the page, else it is UTF-8. Names mean what they mean in HTML:
/// `ISO-8859-1` and `US-ASCII` are windows-1252, and UTF-16 in a `<meta>` is
/// UTF-8. Bytes that are wrong in the encoding are
/// [`Error::Encoding`](crate::Error::Encoding), where a browser shows U+FFFD.
/// A page that names no encoding gives its first statement only when 1,024
/// bytes or its end have arrived, unless the caller tells the encoding.
///
/// Cancellation: dropping a pending `next` future loses nothing, and the
/// next call continues where it waited.
pub struct HtmlReader<R> {
    extraction: Extraction<HtmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> HtmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`HtmlReader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, mut buffers: ReaderBuffers) -> Self {
        let copier = PatternCopier::new(config.max_bytes.get());
        let out = std::mem::take(&mut buffers.out);
        let events = HtmlEvents::new(source, config.clone(), buffers);
        Self {
            extraction: Extraction::new(events, Some(copier), out, config),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        let (events, out) = self.extraction.into_parts();
        ReaderBuffers {
            out,
            ..events.into_buffers()
        }
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.extraction.next().await
    }

    /// The `<script type="application/ld+json">` elements so far, whose
    /// content is not read. All of them are counted once the reader has
    /// returned `None`.
    #[must_use]
    pub const fn json_ld_scripts(&self) -> JsonLdScripts {
        self.extraction.json_ld_scripts()
    }

    /// The prefixes that the document has declared so far with `prefix` and
    /// `xmlns:`, in document order, each with the namespace it was bound to
    /// first.
    ///
    /// Labels are in lower case, as RDFa compares them, and a namespace is as
    /// the document wrote it, so it can be relative. The prefixes of the
    /// initial context, which RDFa defines for every document, are not
    /// declared. Nothing is reported unless
    /// [`Config::with_declared_prefixes`] asked for it, and the list is
    /// complete once the reader has returned `None`.
    pub fn declared_prefixes(
        &self,
    ) -> impl Iterator<Item = (&PrefixLabel<String>, &IriRef<String>)> {
        self.extraction.declared_prefixes()
    }

    /// Whether the document wrote the datatype of the literal in the
    /// statement returned last, or its syntax implied it. `None` without a
    /// literal.
    ///
    /// A `datatype` attribute that names one is [`DatatypeOrigin::Written`],
    /// also when it names `xsd:string`. [`DatatypeOrigin::Implied`] are a
    /// literal without the attribute, with or without a language, one with
    /// `datatype=""`, and a `<time>` value whose form gives the datatype. RDF
    /// counts a plain literal and one of type `xsd:string` as one term, so
    /// the statement itself cannot tell. A copy of an `rdfa:Pattern`
    /// statement has the answer of the original.
    pub const fn datatype_origin(&self) -> Option<DatatypeOrigin> {
        self.extraction.datatype_origin()
    }

    /// The encoding in which the page is read, whatever it says itself.
    /// UTF-16 has its byte order.
    ///
    /// `None` until the start of the page has told it, which is at the latest
    /// when [`Self::next`] returns first. After an error it is what was known
    /// by then: nothing for a page that names an encoding that cannot be read.
    pub fn encoding(&self) -> Option<CharacterEncoding> {
        self.extraction.encoding()
    }

    /// The name of the encoding in the first 1,024 bytes of the page, as it
    /// is written: in a `<meta>`, or else in an XML declaration. It is also
    /// here if it is not used, because a byte order mark or the caller told
    /// the encoding, or because nobody knows the name.
    ///
    /// `None` for a page that names none there, and until that part of it has
    /// been read. Pages often say something wrong about themselves: compare
    /// it with [`Self::encoding`].
    pub fn declared_encoding(&self) -> Option<&str> {
        self.extraction.declared_encoding()
    }

    /// Where the document could not be read further: the byte offset and
    /// line of the start of the tag, comment or run of text at which reading
    /// failed. It does not depend on how the source divides its bytes into
    /// reads.
    ///
    /// `None` until reading fails, and also when the source failed, which
    /// says nothing about the document.
    pub const fn error_position(&self) -> Option<DocumentPosition> {
        self.extraction.error_position()
    }
}
