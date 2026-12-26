//! The streaming XML event loop shared by XML+RDFa and XHTML+RDFa.

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use quick_xml::NsReader;
use quick_xml::events::Event;
use rdf_structural_model::{DatatypeOrigin, DocumentPosition, Triple};
use tokio::io::AsyncRead;

use crate::budget::RETAINED_TEXT;
use crate::buffers::XmlScratch;
use crate::declared::DeclaredPrefixes;
use crate::extraction::{Events, Extraction};
use crate::host::Host;
use crate::json_ld_scripts::JsonLdScripts;
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::terms::{check_xml, xml_char, xml_space};
use crate::xml_input::XmlInput;
use crate::{Config, Error, ReaderBuffers};

/// Pulls RDFa statements from one XML+RDFa document.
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
    reader: NsReader<XmlInput<R>>,
    processor: Processor,
    host: Host,
    limit: usize,
    // bounded: one XML token, capped by the document byte limit.
    buffer: Vec<u8>,
    /// Room for the next document; unused by this one.
    head: Vec<u8>,
    input: Vec<u8>,
    root_seen: bool,
    declaration_seen: bool,
}

impl<R: AsyncRead + Unpin> XmlEvents<R> {
    /// Reads in `buffers`, whose outbox is the caller's.
    pub(crate) fn new(source: R, config: Config, host: Host, buffers: ReaderBuffers) -> Self {
        let limit = config.max_bytes.get();
        let mut reader =
            NsReader::from_reader(XmlInput::new(source, config.memory.max_input, limit));
        reader.config_mut().expand_empty_elements = true;
        reader.config_mut().check_comments = true;
        Self {
            reader,
            processor: Processor::new(config, host, buffers.processor),
            host,
            limit,
            buffer: buffers.xml.event,
            head: buffers.xml.head,
            input: buffers.input,
            root_seen: false,
            declaration_seen: false,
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

    fn position(&self) -> DocumentPosition {
        self.reader.get_ref().event_position()
    }

    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        self.buffer.clear();
        self.reader.get_mut().begin();
        let event = self.reader.read_event_into_async(&mut self.buffer).await;
        let consumed = self.reader.get_ref().consumed();
        if consumed > self.limit as u64 {
            return Err(Error::InputLimit { limit: self.limit });
        }
        out.expansion.read_to(consumed);
        let processor = &mut self.processor;
        match event.map_err(Error::of_tokenizer)? {
            Event::Start(element) => {
                if processor.is_outside_root() && self.root_seen {
                    return Err(Error::Syntax("multiple document elements"));
                }
                self.root_seen = true;
                let position = self.reader.buffer_position();
                processor.start(self.reader.resolver(), &element, position, out)?;
            }
            Event::End(element) => processor.end(element.as_ref(), out)?,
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
                    None => match reference.as_ref() {
                        "amp" => '&',
                        "lt" => '<',
                        "gt" => '>',
                        "apos" => '\'',
                        "quot" => '"',
                        _ => return Err(Error::Unsupported("custom XML entity")),
                    },
                };
                processor.characters(
                    &["&", reference.as_ref(), ";"],
                    decoded.encode_utf8(&mut [0; 4]),
                )?;
            }
            Event::Decl(declaration) if !self.root_seen && !self.declaration_seen => {
                if declaration.version()?.as_ref() != "1.0"
                    || declaration
                        .encoding()
                        .transpose()
                        .map_err(|_| Error::Syntax("invalid XML encoding declaration"))?
                        .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("UTF-8"))
                {
                    return Err(Error::Unsupported("only UTF-8 XML 1.0"));
                }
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
            Event::DocType(doctype) if self.host.is_html_family() && !self.root_seen => {
                // An external XHTML DTD identifier is informative only; an
                // internal subset could declare entities and is refused.
                if doctype.as_ref().contains('[') {
                    return Err(Error::Unsupported("DTD internal subset"));
                }
            }
            Event::DocType(_) => return Err(Error::Unsupported("DTD")),
            Event::Decl(_) | Event::Empty(_) => return Err(Error::Syntax("unexpected XML event")),
            Event::Eof if self.root_seen && processor.is_outside_root() => return Ok(false),
            Event::Eof => return Err(Error::Syntax("missing or incomplete document element")),
        }
        Ok(true)
    }
}
