//! The streaming XML event loop shared by XML+RDFa and XHTML+RDFa.

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use quick_xml::Reader;
use quick_xml::events::Event;
use quick_xml::name::NamespaceResolver;
use rdf_structural_model::{DatatypeOrigin, DocumentPosition, Triple};
use tokio::io::AsyncRead;
use xml_input::CharacterEncoding;

use crate::budget::RETAINED_TEXT;
use crate::buffers::XmlScratch;
use crate::declared::DeclaredPrefixes;
use crate::document_type::DocumentType;
use crate::extraction::{Events, Extraction};
use crate::host::Host;
use crate::input::XmlInput;
use crate::json_ld_scripts::JsonLdScripts;
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::terms::{check_xml, xml_char, xml_space};
use crate::{Config, Error, ReaderBuffers};

/// Pulls RDFa statements from one XML+RDFa document.
///
/// The document is in the encoding of its byte order mark, of
/// [`Config::with_encoding`] or of its XML declaration, or else in UTF-8.
///
/// The input byte bound also bounds XML token size. A bounded stack retains
/// context changes. Open text literals share one input-bounded text buffer.
/// Open XML literals share one fragment buffer bounded by the XML literal
/// limit. Lists retain bounded head/tail state. The source is read on demand,
/// at most one input buffer ahead, only while the caller awaits
/// [`XmlReader::next`]. An error ends the document, and
/// [`XmlReader::error_position`] tells where it could not be read.
///
/// Cancellation: dropping a pending `next` future can lose bytes that the
/// XML tokenizer already consumed. The next call then returns
/// [`Error::Interrupted`] instead of silently continuing after the gap, and
/// later calls return [`Error::Failed`].
pub struct XmlReader<R> {
    extraction: Extraction<XmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> XmlReader<R> {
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

    /// As [`XmlReader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, mut buffers: ReaderBuffers) -> Self {
        let out = std::mem::take(&mut buffers.out);
        let events = XmlEvents::new(source, config.clone(), Host::Xml, buffers);
        Self {
            extraction: Extraction::new(events, None, out, config),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        let (events, out) = self.extraction.into_parts();
        ReaderBuffers {
            out,
            ..events.into_parts().1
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

    /// The encoding in which the document is read, whatever its XML
    /// declaration says. UTF-16 has its byte order.
    ///
    /// `None` before the first call of [`Self::next`]. After an error it is
    /// what was known by then: nothing for an encoding that is unknown.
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

/// One XML document read event by event through the RDFa processor.
pub(crate) struct XmlEvents<R> {
    reader: Reader<XmlInput<R>>,
    namespaces: NamespaceResolver,
    /// In a box, as few documents declare anything.
    document_type: Option<Box<DocumentType>>,
    processor: Processor,
    limit: usize,
    // bounded: one XML token, capped by the document byte limit.
    buffer: Vec<u8>,
    /// Room for the next document; unused by this one.
    head: Vec<u8>,
    input: Vec<u8>,
    root_seen: bool,
    declaration_seen: bool,
    /// The name of the encoding in the XML declaration.
    declared_encoding: Option<Box<str>>,
    /// Whether the XML declaration says that no external DTD matters.
    standalone: bool,
    /// Whether an event was read, so that no XML declaration can follow that
    /// the source has seen.
    started: bool,
}

impl<R: AsyncRead + Unpin> XmlEvents<R> {
    /// Reads in `buffers`, whose outbox is the caller's.
    pub(crate) fn new(source: R, config: Config, host: Host, buffers: ReaderBuffers) -> Self {
        let limit = config.max_bytes.get();
        let mut reader = Reader::from_reader(XmlInput::new(source, &config));
        reader.config_mut().expand_empty_elements = true;
        reader.config_mut().check_comments = true;
        Self {
            reader,
            namespaces: NamespaceResolver::default(),
            document_type: None,
            processor: Processor::new(config, host, buffers.processor),
            limit,
            buffer: buffers.xml.event,
            head: buffers.xml.head,
            input: buffers.input,
            root_seen: false,
            declaration_seen: false,
            declared_encoding: None,
            standalone: false,
            started: false,
        }
    }

    /// The source and the emptied buffers.
    pub(crate) fn into_parts(mut self) -> (R, ReaderBuffers) {
        let source = self.reader.into_inner().into_inner();
        self.buffer.clear();
        self.buffer.shrink_to(RETAINED_TEXT);
        let buffers = ReaderBuffers {
            input: self.input,
            xml: XmlScratch {
                event: self.buffer,
                head: self.head,
            },
            processor: self.processor.into_buffers(),
            out: Outbox::default(),
        };
        (source, buffers)
    }
}

impl<R: AsyncRead + Unpin> Events for XmlEvents<R> {
    const RESUMES: bool = false;

    fn declared(&self) -> Option<&DeclaredPrefixes> {
        self.processor.declared.as_ref()
    }

    fn encoding(&self) -> Option<CharacterEncoding> {
        self.reader.get_ref().encoding()
    }

    fn declared_encoding(&self) -> Option<&str> {
        let refused = || self.reader.get_ref().refused_encoding();
        self.declared_encoding.as_deref().or_else(refused)
    }

    fn position(&self) -> DocumentPosition {
        self.reader.get_ref().event_position()
    }

    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        self.buffer.clear();
        self.reader.get_mut().begin();
        let event = self.reader.read_event_into_async(&mut self.buffer).await;
        let consumed = self.reader.get_mut().consumed()?;
        out.expansion.read_to(consumed);
        let is_first = !std::mem::replace(&mut self.started, true);
        let processor = &mut self.processor;
        let event = match event {
            Ok(event) => event,
            Err(error) => return Err(self.reader.get_ref().read_error(error, &self.buffer)),
        };
        match event {
            Event::Start(element) => {
                if processor.is_outside_root() && self.root_seen {
                    return Err(Error::Syntax("multiple document elements"));
                }
                self.root_seen = true;
                let element = match &mut self.document_type {
                    Some(declared) => declared.plain(element)?,
                    None => element,
                };
                self.namespaces
                    .push(&element)
                    .map_err(quick_xml::Error::from)?;
                let position = self.reader.buffer_position();
                processor.start(&self.namespaces, &element, position, out)?;
                if let Some(declared) = &self.document_type {
                    declared.check_growth(consumed)?;
                }
            }
            Event::End(element) => {
                processor.end(element.as_ref(), out)?;
                self.namespaces.pop();
            }
            Event::Text(value) => {
                check_xml(value.as_ref())?;
                if processor.is_outside_root() && !value.as_ref().bytes().all(xml_space) {
                    return Err(Error::Syntax("text outside document element"));
                }
                processor.characters(&[value.as_ref()], &value.xml10_content())?;
            }
            Event::CData(value) => {
                check_xml(value.as_ref())?;
                if processor.is_outside_root() {
                    return Err(Error::Syntax("CDATA outside document element"));
                }
                processor.characters(
                    &["<![CDATA[", value.as_ref(), "]]>"],
                    &value.xml10_content(),
                )?;
            }
            Event::GeneralRef(reference) => {
                if processor.is_outside_root() {
                    return Err(Error::Syntax("entity outside document element"));
                }
                let decoded = match reference.resolve_char_ref()? {
                    Some(c) if xml_char(c) => c,
                    Some(_) => return Err(Error::Syntax("invalid XML character reference")),
                    None => match (reference.as_ref(), &mut self.document_type) {
                        ("amp", _) => '&',
                        ("lt", _) => '<',
                        ("gt", _) => '>',
                        ("apos", _) => '\'',
                        ("quot", _) => '"',
                        (name, Some(declared)) => {
                            processor.replacement(declared.expand(name)?)?;
                            declared.check_growth(consumed)?;
                            return Ok(true);
                        }
                        (_, None) => return Err(Error::Syntax("undeclared XML entity")),
                    },
                };
                processor.characters(
                    &["&", reference.as_ref(), ";"],
                    decoded.encode_utf8(&mut [0; 4]),
                )?;
            }
            Event::Decl(declaration) if !self.root_seen && !self.declaration_seen => {
                let encoding = declaration.encoding().transpose();
                if let Ok(Some(name)) = &encoding {
                    self.declared_encoding = Some(name.as_ref().into());
                }
                if declaration.version()?.as_ref() != "1.0" {
                    return Err(Error::Unsupported("another XML version than 1.0"));
                }
                let encoding =
                    encoding.map_err(|_| Error::Syntax("invalid XML encoding declaration"))?;
                // The source has read the document in the encoding, unless
                // something stands before the declaration.
                if !is_first && encoding.is_some_and(|name| !name.eq_ignore_ascii_case("UTF-8")) {
                    return Err(Error::Unsupported(
                        "an encoding in an XML declaration that does not start the document",
                    ));
                }
                self.standalone =
                    matches!(declaration.standalone(), Some(Ok(value)) if value.as_ref() == "yes");
                self.declaration_seen = true;
            }
            Event::Comment(text) => {
                check_xml(text.as_ref())?;
                processor.capture(&["<!--", text.as_ref(), "-->"])?;
            }
            Event::PI(text) => {
                check_xml(text.as_ref())?;
                processor.capture(&["<?", text.as_ref(), "?>"])?;
            }
            Event::DocType(doctype) => {
                if self.root_seen || self.document_type.is_some() {
                    return Err(Error::Syntax("DOCTYPE must occur once before the root"));
                }
                let content = doctype.as_ref();
                let declared = DocumentType::parse(content, self.standalone, self.limit)?;
                self.document_type = Some(Box::new(declared));
            }
            Event::Decl(_) | Event::Empty(_) => return Err(Error::Syntax("unexpected XML event")),
            Event::Eof if self.root_seen && processor.is_outside_root() => return Ok(false),
            Event::Eof => return Err(Error::Syntax("missing or incomplete document element")),
        }
        Ok(true)
    }
}
