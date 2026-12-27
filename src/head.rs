//! The XHTML document head, read ahead so that `<base>` applies throughout.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use quick_xml::events::Event;
use quick_xml::name::{NamespaceResolver, ResolveResult};
use quick_xml::{Reader, XmlVersion};
use rdf_structural_model::DocumentPosition;
use tokio::io::{AsyncRead, ReadBuf};

use crate::document_type::DocumentType;
use crate::input::XmlInput;
use crate::{Config, Error, ReaderBuffers};

const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// A source that keeps a copy of every byte read through it.
///
/// bounded: it records only while the head is read ahead, and the head is
/// capped by the document byte limit.
struct Recording<R> {
    source: R,
    recorded: Vec<u8>,
}

impl<R: AsyncRead + Unpin> AsyncRead for Recording<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let start = buffer.filled().len();
        let poll = Pin::new(&mut self.source).poll_read(context, buffer);
        if let Poll::Ready(Ok(())) = poll {
            let read = buffer.filled()[start..].to_vec();
            self.recorded.extend_from_slice(&read);
        }
        poll
    }
}

/// The bytes read ahead up to the end of the document head.
pub(crate) struct Head<R> {
    /// Every byte taken from the source while looking for `<base>`.
    pub(crate) bytes: Vec<u8>,
    /// The rest of the source, still unread.
    pub(crate) rest: R,
    /// The `href` of the first XHTML `<base>` element in the head.
    pub(crate) base: Option<String>,
    /// Where that element starts.
    pub(crate) position: DocumentPosition,
}

impl<R: AsyncRead + Unpin> Head<R> {
    /// Read `source` up to the first `<base>`, the end of `head` or the
    /// first other child of the root element, whichever comes first.
    ///
    /// Malformed input ends the read-ahead without a base; the extraction
    /// pass that follows reports the error. So do nesting deeper than the
    /// depth limit and a DOCTYPE that makes the document grow too much. Only
    /// a failure of the source is an error here.
    ///
    /// It reads through `buffers`, which are left ready for the extraction.
    pub(crate) async fn read(
        source: R,
        config: &Config,
        buffers: &mut ReaderBuffers,
    ) -> Result<Self, Error> {
        let recording = Recording {
            source,
            recorded: std::mem::take(&mut buffers.xml.head),
        };
        let mut reader = Reader::from_reader(XmlInput::new(recording, config));
        let mut namespaces = NamespaceResolver::default();
        let mut document_type = None;
        let mut standalone = false;
        let mut buffer = std::mem::take(&mut buffers.xml.event);
        let mut depth = 0_usize;
        let base = loop {
            buffer.clear();
            reader.get_mut().begin();
            let event = match reader.read_event_into_async(&mut buffer).await {
                Ok(event) => event,
                Err(error) => match reader.get_ref().read_error(error, &buffer) {
                    error @ Error::Io(_) => return Err(error),
                    _ => break None,
                },
            };
            // The document limit ends the head too.
            let Ok(consumed) = reader.get_mut().consumed() else {
                break None;
            };
            let is_xhtml = |namespaces: &NamespaceResolver, name| {
                let (namespace, _) = namespaces.resolve_element(name);
                matches!(namespace, ResolveResult::Bound(ns) if ns.0 == XHTML)
            };
            let (element, opens) = match event {
                Event::Start(element) => (element, true),
                Event::Empty(element) => (element, false),
                Event::End(element) => {
                    if depth <= 2
                        && element.local_name().as_ref() == "head"
                        && is_xhtml(&namespaces, element.name())
                    {
                        break None;
                    }
                    namespaces.pop();
                    depth = depth.saturating_sub(1);
                    continue;
                }
                Event::Decl(declaration) => {
                    standalone = matches!(declaration.standalone(), Some(Ok(value)) if value.as_ref() == "yes");
                    continue;
                }
                Event::DocType(content) => {
                    let limit = config.max_bytes.get();
                    match DocumentType::parse(content.as_ref(), standalone, limit) {
                        Ok(declared) => document_type = Some(declared),
                        Err(_) => break None,
                    }
                    continue;
                }
                Event::Eof => break None,
                _ => continue,
            };
            let element = match &mut document_type {
                Some(declared) => {
                    let Ok(element) = declared.plain(element) else {
                        break None;
                    };
                    if declared.check_growth(consumed).is_err() {
                        break None;
                    }
                    element
                }
                None => element,
            };
            if namespaces.push(&element).is_err() {
                break None;
            }
            let xhtml = is_xhtml(&namespaces, element.name());
            let name = element.local_name();
            if xhtml && name.as_ref() == "base" {
                if let Some(href) = element.try_get_attribute("href").ok().flatten() {
                    break href
                        .normalized_value(XmlVersion::Explicit1_0)
                        .ok()
                        .map(|value| value.into_owned());
                }
            } else if depth == 1 && !(xhtml && name.as_ref() == "head") {
                break None;
            }
            if opens {
                depth += 1;
            } else {
                namespaces.pop();
            }
            if depth > config.max_depth.get() {
                break None;
            }
        };
        let position = reader.get_ref().event_position();
        let recording = reader.into_inner().into_inner();
        buffers.xml.event = buffer;
        Ok(Self {
            position,
            bytes: recording.recorded,
            rest: recording.source,
            base,
        })
    }
}
