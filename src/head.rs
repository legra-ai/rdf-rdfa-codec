//! The XHTML document head, read ahead so that `<base>` applies throughout.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use quick_xml::events::Event;
use quick_xml::name::ResolveResult;
use quick_xml::{NsReader, XmlVersion};
use rdf_structural_model::DocumentPosition;
use tokio::io::{AsyncRead, BufReader, ReadBuf};

use crate::budget::MemoryPlan;
use crate::{Error, ReaderBuffers};

const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// A source that keeps a copy of every byte read through it.
///
/// bounded: it records only while the head is read ahead, and the head is
/// capped by the document byte limit, which the caller applies upstream.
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
    /// pass that follows reports the error. So does nesting deeper than
    /// `max_depth`. Only a failure of the source is an error here.
    ///
    /// It reads through `buffers`, which are left ready for the extraction.
    pub(crate) async fn read(
        source: R,
        plan: MemoryPlan,
        max_depth: usize,
        buffers: &mut ReaderBuffers,
    ) -> Result<Self, Error> {
        let recording = Recording {
            source,
            recorded: std::mem::take(&mut buffers.xml.head),
        };
        let mut reader = NsReader::from_reader(BufReader::with_capacity(plan.max_input, recording));
        let mut buffer = std::mem::take(&mut buffers.xml.event);
        let mut depth = 0_usize;
        let mut start;
        let base = loop {
            buffer.clear();
            start = reader.buffer_position();
            let event = match reader.read_resolved_event_into_async(&mut buffer).await {
                Ok(event) => event,
                Err(error @ quick_xml::Error::Io(_)) => return Err(Error::of_tokenizer(error)),
                Err(_) => break None,
            };
            let (namespace, event) = event;
            let xhtml = matches!(namespace, ResolveResult::Bound(ns) if ns.0 == XHTML);
            let (element, opens) = match &event {
                Event::Start(element) => (element, true),
                Event::Empty(element) => (element, false),
                Event::End(element) => {
                    if depth <= 2 && xhtml && element.local_name().as_ref() == "head" {
                        break None;
                    }
                    depth = depth.saturating_sub(1);
                    continue;
                }
                Event::Eof => break None,
                _ => continue,
            };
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
            }
            if depth > max_depth {
                break None;
            }
        };
        let recording = reader.into_inner().into_inner();
        buffers.xml.event = buffer;
        let bytes = recording.recorded;
        let start = usize::try_from(start).map_or(bytes.len(), |start| start.min(bytes.len()));
        Ok(Self {
            position: DocumentPosition::START.after(&bytes[..start]),
            bytes,
            rest: recording.source,
            base,
        })
    }
}
