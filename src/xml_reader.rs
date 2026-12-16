//! The streaming XML event loop shared by XML+RDFa and XHTML+RDFa.

use quick_xml::NsReader;
use quick_xml::events::Event;
use rdf_structural_model::Triple;
use tokio::io::{AsyncRead, AsyncReadExt, BufReader};

use crate::host::Host;
use crate::processor::Processor;
use crate::terms::{check_xml, xml_char, xml_space};
use crate::{Config, Error};

const READ_AHEAD: usize = 8192;

/// Read the supported XML+RDFa subset and await each triple.
///
/// The input byte bound also bounds XML token size. A bounded stack retains
/// context changes. Open text literals share one input-bounded text buffer.
/// Open XML literals share one fragment buffer bounded by the XML input cap.
/// Lists retain bounded head/tail state and await each emitted triple. The
/// source may read ahead by one 8 KiB buffer. Errors stop parsing. Earlier
/// triples already accepted by the sink remain.
pub async fn read_xml<R, F, E>(source: R, config: &Config, mut sink: F) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    process(source, config, Host::Xml, &mut sink).await
}

/// Stream one XML document through the RDFa processor for `host`.
pub(crate) async fn process<R, F, E>(
    source: R,
    config: &Config,
    host: Host,
    sink: &mut F,
) -> Result<(), Error<E>>
where
    R: AsyncRead + Unpin,
    F: AsyncFnMut(Triple) -> Result<(), E>,
{
    let limit = config.max_bytes.get();
    let source = source.take((limit as u64).saturating_add(1));
    let mut reader = NsReader::from_reader(BufReader::with_capacity(READ_AHEAD, source));
    reader.config_mut().expand_empty_elements = true;
    reader.config_mut().check_comments = true;
    let mut processor = Processor::new(config, host);
    let mut buffer = Vec::new();
    let mut root_seen = false;
    let mut declaration_seen = false;
    loop {
        let event = reader.read_event_into_async(&mut buffer).await;
        if reader.buffer_position() > limit as u64 || reader.get_ref().get_ref().limit() == 0 {
            return Err(Error::InputLimit { limit });
        }
        match event? {
            Event::Start(element) => {
                if processor.is_outside_root() && root_seen {
                    return Err(Error::Syntax("multiple document elements"));
                }
                root_seen = true;
                let position = reader.buffer_position();
                processor
                    .start(reader.resolver(), &element, position, sink)
                    .await?;
            }
            Event::End(element) => processor.end(element.as_ref(), sink).await?,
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
            Event::Decl(declaration) if !root_seen && !declaration_seen => {
                if declaration.version()?.as_ref() != "1.0"
                    || declaration
                        .encoding()
                        .transpose()
                        .map_err(|_| Error::Syntax("invalid XML encoding declaration"))?
                        .is_some_and(|encoding| !encoding.eq_ignore_ascii_case("UTF-8"))
                {
                    return Err(Error::Unsupported("only UTF-8 XML 1.0"));
                }
                declaration_seen = true;
            }
            Event::Comment(text) => {
                check_xml(text.as_ref())?;
                processor.capture(&["<!--", text.as_ref(), "-->"])?;
            }
            Event::PI(text) => {
                check_xml(text.as_ref())?;
                processor.capture(&["<?", text.as_ref(), "?>"])?;
            }
            Event::DocType(doctype) if host.is_html_family() && !root_seen => {
                // An external XHTML DTD identifier is informative only; an
                // internal subset could declare entities and is refused.
                if doctype.as_ref().contains('[') {
                    return Err(Error::Unsupported("DTD internal subset"));
                }
            }
            Event::DocType(_) => return Err(Error::Unsupported("DTD")),
            Event::Decl(_) | Event::Empty(_) => return Err(Error::Syntax("unexpected XML event")),
            Event::Eof if root_seen && processor.is_outside_root() => return Ok(()),
            Event::Eof => return Err(Error::Syntax("missing or incomplete document element")),
        }
        buffer.clear();
    }
}
