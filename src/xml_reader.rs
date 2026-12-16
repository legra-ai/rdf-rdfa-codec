//! The streaming XML event loop shared by XML+RDFa and XHTML+RDFa.

use quick_xml::NsReader;
use quick_xml::events::Event;
use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader, Take};

use crate::extraction::Extraction;
use crate::host::Host;
use crate::outbox::Outbox;
use crate::processor::Processor;
use crate::terms::{check_xml, xml_char, xml_space};
use crate::{Config, Error};

const READ_AHEAD: usize = 8192;

/// Pulls RDFa statements from one XML+RDFa document.
///
/// The input byte bound also bounds XML token size. A bounded stack retains
/// context changes. Open text literals share one input-bounded text buffer.
/// Open XML literals share one fragment buffer bounded by the XML literal
/// limit. Lists retain bounded head/tail state. The source is read on demand,
/// at most one 8 KiB buffer ahead, only while the caller awaits
/// [`XmlReader::next`]. An error ends the document.
pub struct XmlReader<R> {
    extraction: Extraction<R>,
}

impl<R: AsyncRead + Unpin> XmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self {
            extraction: Extraction::new(XmlEvents::new(source, config.clone(), Host::Xml)),
        }
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.extraction.next().await
    }
}

/// One XML document read event by event through the RDFa processor.
pub(crate) struct XmlEvents<R> {
    reader: NsReader<BufReader<Take<R>>>,
    processor: Processor,
    host: Host,
    limit: usize,
    // bounded: one XML token, capped by the document byte limit.
    buffer: Vec<u8>,
    root_seen: bool,
    declaration_seen: bool,
}

impl<R: AsyncRead + Unpin> XmlEvents<R> {
    pub(crate) fn new(source: R, config: Config, host: Host) -> Self {
        let limit = config.max_bytes.get();
        let source = source.take((limit as u64).saturating_add(1));
        let mut reader = NsReader::from_reader(BufReader::with_capacity(READ_AHEAD, source));
        reader.config_mut().expand_empty_elements = true;
        reader.config_mut().check_comments = true;
        Self {
            reader,
            processor: Processor::new(config, host),
            host,
            limit,
            buffer: Vec::new(),
            root_seen: false,
            declaration_seen: false,
        }
    }

    /// Process one XML event into `out`. Returns false at the document end.
    pub(crate) async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error> {
        self.buffer.clear();
        let event = self.reader.read_event_into_async(&mut self.buffer).await;
        if self.reader.buffer_position() > self.limit as u64
            || self.reader.get_ref().get_ref().limit() == 0
        {
            return Err(Error::InputLimit { limit: self.limit });
        }
        let processor = &mut self.processor;
        match event? {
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
