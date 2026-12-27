//! XHTML+RDFa 1.1 and the XML serialization of HTML+RDFa 1.1.

use std::io::Cursor;

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use rdf_structural_model::{DatatypeOrigin, DocumentPosition, Triple};
use tokio::io::{AsyncRead, AsyncReadExt, Chain};
use xml_input::CharacterEncoding;

use crate::budget::RETAINED_TEXT;
use crate::copy::PatternCopier;
use crate::declared::DeclaredPrefixes;
use crate::document::based;
use crate::extraction::{Events, Extraction};
use crate::head::Head;
use crate::host::Host;
use crate::json_ld_scripts::JsonLdScripts;
use crate::outbox::Outbox;
use crate::xml_reader::XmlEvents;
use crate::{Config, Error, ReaderBuffers};

/// The read-ahead head followed by the rest of the same source.
type Resumed<R> = Chain<Cursor<Vec<u8>>, R>;

/// Where reading an XHTML document stands.
enum Phase<R> {
    /// The head has not been read yet.
    Head {
        source: R,
        config: Box<Config>,
        buffers: Box<ReaderBuffers>,
    },
    /// The document is read from its start.
    Body(Box<XmlEvents<Resumed<R>>>),
    /// The head is being read, or could not be read.
    Taken { position: DocumentPosition },
}

/// One document of an XHTML host language.
struct XhtmlEvents<R> {
    host: Host,
    phase: Phase<R>,
}

impl<R: AsyncRead + Unpin> XhtmlEvents<R> {
    fn extraction(
        source: R,
        config: &Config,
        host: Host,
        mut buffers: ReaderBuffers,
    ) -> Extraction<Self> {
        let out = std::mem::take(&mut buffers.out);
        let copier = host
            .copies_properties()
            .then(|| PatternCopier::new(config.max_bytes.get()));
        let events = Self {
            host,
            phase: Phase::Head {
                source,
                config: Box::new(config.clone()),
                buffers: Box::new(buffers),
            },
        };
        Extraction::new(events, copier, out, config)
    }

    /// Read the head ahead, then resume the same source from its start.
    async fn begin(
        &mut self,
        source: R,
        config: &Config,
        mut buffers: ReaderBuffers,
    ) -> Result<(), Error> {
        let head = Head::read(source, config, &mut buffers).await?;
        self.phase = Phase::Taken {
            position: head.position,
        };
        let based_config = based(config, head.base.as_deref(), config.max_bytes)?;
        let resumed = Cursor::new(head.bytes).chain(head.rest);
        let events = XmlEvents::new(resumed, based_config, self.host, buffers);
        self.phase = Phase::Body(Box::new(events));
        Ok(())
    }

    fn into_buffers(extraction: Extraction<Self>) -> ReaderBuffers {
        let (events, out) = extraction.into_parts();
        let mut buffers = match events.phase {
            Phase::Head { buffers, .. } => *buffers,
            Phase::Body(events) => {
                let (resumed, mut buffers) = events.into_parts();
                let mut head = resumed.into_inner().0.into_inner();
                head.clear();
                head.shrink_to(RETAINED_TEXT);
                buffers.xml.head = head;
                buffers
            }
            Phase::Taken { .. } => ReaderBuffers::new(),
        };
        buffers.out = out;
        buffers
    }
}

impl<R: AsyncRead + Unpin> Events for XhtmlEvents<R> {
    const RESUMES: bool = false;

    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        if let Phase::Body(events) = &mut self.phase {
            return events.step(out).await;
        }
        let taken = Phase::Taken {
            position: DocumentPosition::START,
        };
        let Phase::Head {
            source,
            config,
            buffers,
        } = std::mem::replace(&mut self.phase, taken)
        else {
            return Err(Error::Failed);
        };
        self.begin(source, &config, *buffers).await?;
        Ok(true)
    }

    fn declared(&self) -> Option<&DeclaredPrefixes> {
        match &self.phase {
            Phase::Body(events) => events.declared(),
            Phase::Head { .. } | Phase::Taken { .. } => None,
        }
    }

    fn encoding(&self) -> Option<CharacterEncoding> {
        match &self.phase {
            Phase::Body(events) => events.encoding(),
            Phase::Head { .. } | Phase::Taken { .. } => None,
        }
    }

    fn declared_encoding(&self) -> Option<&str> {
        match &self.phase {
            Phase::Body(events) => events.declared_encoding(),
            Phase::Head { .. } | Phase::Taken { .. } => None,
        }
    }

    fn position(&self) -> DocumentPosition {
        match &self.phase {
            Phase::Head { .. } => DocumentPosition::START,
            Phase::Body(events) => events.position(),
            Phase::Taken { position } => *position,
        }
    }
}

/// Pulls statements from one XML-serialized HTML+RDFa 1.1 (XHTML5) document.
///
/// The document head is read ahead, within the byte limit, so that its
/// `<base>` applies to the whole document. A `<base>` outside the head is
/// not honoured. `rdfa:copy` statements and pattern statements are held
/// back until the document ends. An error ends the document.
///
/// Cancellation: dropping a pending `next` future can lose bytes that the
/// XML tokenizer already consumed. The next call then returns
/// [`Error::Interrupted`] instead of silently continuing after the gap, and
/// later calls return [`Error::Failed`].
pub struct XhtmlReader<R> {
    extraction: Extraction<XhtmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> XhtmlReader<R> {
    /// Read the bytes of a document as they were stored or sent.
    ///
    /// Do not pass the bytes of text that is already decoded: its XML
    /// declaration still names the old encoding, so the reader decodes it a
    /// second time and gives wrong characters without an error. With
    /// `encoding="ISO-8859-1"`, `é` becomes `Ã©`. Use [`Self::from_text`]
    /// for a `&str`, and for a stream of decoded text
    /// [`Config::with_encoding`] with
    /// [`CharacterEncoding::UTF_8`](crate::CharacterEncoding::UTF_8).
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`XhtmlReader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        Self {
            extraction: XhtmlEvents::extraction(source, config, Host::Html, buffers),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        XhtmlEvents::into_buffers(self.extraction)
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

    /// The encoding in which the document is read, whatever its XML
    /// declaration says. UTF-16 has its byte order.
    ///
    /// `None` before the first call of [`Self::next`]. After an error it is
    /// what was known by then: nothing for an encoding that is unknown, or
    /// if the source failed within the document head.
    pub fn encoding(&self) -> Option<CharacterEncoding> {
        self.extraction.encoding()
    }

    /// The name of the encoding in the XML declaration, as it is written,
    /// also if it is not used or was refused.
    ///
    /// `None` before the first call of [`Self::next`], and for a document
    /// that names none. If it means another encoding than
    /// [`Self::encoding`], the document says something wrong about itself.
    pub fn declared_encoding(&self) -> Option<&str> {
        self.extraction.declared_encoding()
    }

    /// Where the document could not be read further: the byte offset and
    /// line of the start of the XML event (tag, text, comment and so on)
    /// at which reading failed. It does not depend on how the source divides
    /// its bytes into reads.
    ///
    /// `None` until reading fails, and also when that says nothing about the
    /// document: the source failed or a read was cancelled.
    pub const fn error_position(&self) -> Option<DocumentPosition> {
        self.extraction.error_position()
    }
}

/// Pulls statements from one XHTML+RDFa 1.1 document of the XHTML 1.1 family.
///
/// The document head is read ahead, within the byte limit, so that its
/// `<base>` applies to the whole document. An error ends the document.
///
/// Cancellation: dropping a pending `next` future can lose bytes that the
/// XML tokenizer already consumed. The next call then returns
/// [`Error::Interrupted`] instead of silently continuing after the gap, and
/// later calls return [`Error::Failed`].
pub struct Xhtml1Reader<R> {
    extraction: Extraction<XhtmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> Xhtml1Reader<R> {
    /// Read the bytes of a document as they were stored or sent.
    ///
    /// Do not pass the bytes of text that is already decoded: its XML
    /// declaration still names the old encoding, so the reader decodes it a
    /// second time and gives wrong characters without an error. With
    /// `encoding="ISO-8859-1"`, `é` becomes `Ã©`. Use [`Self::from_text`]
    /// for a `&str`, and for a stream of decoded text
    /// [`Config::with_encoding`] with
    /// [`CharacterEncoding::UTF_8`](crate::CharacterEncoding::UTF_8).
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`Xhtml1Reader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, buffers: ReaderBuffers) -> Self {
        Self {
            extraction: XhtmlEvents::extraction(source, config, Host::Xhtml1, buffers),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        XhtmlEvents::into_buffers(self.extraction)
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

    /// The encoding in which the document is read, whatever its XML
    /// declaration says. UTF-16 has its byte order.
    ///
    /// `None` before the first call of [`Self::next`]. After an error it is
    /// what was known by then: nothing for an encoding that is unknown, or
    /// if the source failed within the document head.
    pub fn encoding(&self) -> Option<CharacterEncoding> {
        self.extraction.encoding()
    }

    /// The name of the encoding in the XML declaration, as it is written,
    /// also if it is not used or was refused.
    ///
    /// `None` before the first call of [`Self::next`], and for a document
    /// that names none. If it means another encoding than
    /// [`Self::encoding`], the document says something wrong about itself.
    pub fn declared_encoding(&self) -> Option<&str> {
        self.extraction.declared_encoding()
    }

    /// Where the document could not be read further: the byte offset and
    /// line of the start of the XML event (tag, text, comment and so on)
    /// at which reading failed. It does not depend on how the source divides
    /// its bytes into reads.
    ///
    /// `None` until reading fails, and also when that says nothing about the
    /// document: the source failed or a read was cancelled.
    pub const fn error_position(&self) -> Option<DocumentPosition> {
        self.extraction.error_position()
    }
}
