//! The buffered, bounded input of the XML tokenizer.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use rdf_structural_model::DocumentPosition;
use tokio::io::{AsyncBufRead, AsyncRead, ReadBuf};
use xml_input::{CharacterEncoding, EncodingError, ReadError, Utf8Source};

use crate::{Config, Error};

/// The UTF-8 byte order mark, which may open the text of a document.
pub(crate) const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

/// Where the current event starts.
enum EventStart {
    /// At this index of the block.
    InBlock(usize),
    /// In a block that has been replaced since.
    Earlier(DocumentPosition),
}

/// Reads the source ahead by at most one block of text in UTF-8, and never
/// takes more than one byte beyond the document limit from it.
pub(crate) struct XmlInput<R> {
    source: Utf8Source<R>,
    // bounded: one read-ahead block of the memory budget.
    block: Vec<u8>,
    start: usize,
    end: usize,
    /// How many bytes follow `end`: the first part of a character.
    cut: usize,
    /// The document position of the block's first byte.
    front: DocumentPosition,
    event: EventStart,
    /// The index of the block up to which `passed` counts, and how many bytes
    /// of the document end there.
    passed: (usize, u64),
    /// Whether the block may be in another encoding than the document.
    is_decoded: bool,
    /// Whether the source reported its end.
    ended: bool,
    /// The most bytes the document may have.
    limit: usize,
    /// What is wrong behind the text of the block.
    wrong: Option<EncodingError>,
    /// The same, once the tokenizer has come to it.
    failure: Option<EncodingError>,
}

impl<R> XmlInput<R> {
    /// Read `source` ahead by blocks of the memory budget.
    pub(crate) fn new(source: R, config: &Config) -> Self {
        let limit = config.max_bytes.get();
        // One byte more than allowed shows that a document is too long.
        let mut source = Utf8Source::new(source, (limit as u64).saturating_add(1));
        if let Some(encoding) = config.encoding {
            source = source.with_encoding(encoding);
        }
        Self {
            source,
            block: vec![0; config.memory.max_input],
            start: 0,
            end: 0,
            cut: 0,
            front: DocumentPosition::START,
            event: EventStart::InBlock(0),
            passed: (0, 0),
            is_decoded: true,
            ended: false,
            limit,
            wrong: None,
            failure: None,
        }
    }

    pub(crate) fn into_inner(self) -> R {
        self.source.into_inner()
    }

    /// Mark that the next event starts here.
    pub(crate) const fn begin(&mut self) {
        self.event = EventStart::InBlock(self.start);
    }

    /// The number of bytes of the document the tokenizer has consumed, unless
    /// that is more than the document limit.
    #[inline]
    pub(crate) fn consumed(&mut self) -> Result<u64, Error> {
        let consumed = if self.is_decoded {
            self.consumed_undecoded()
        } else {
            self.front.byte_offset() + self.start as u64
        };
        if consumed > self.limit as u64 {
            return Err(Error::InputLimit { limit: self.limit });
        }
        Ok(consumed)
    }

    /// The same for a block that was decoded, of which only the new part is
    /// counted.
    #[cold]
    fn consumed_undecoded(&mut self) -> u64 {
        let (from, before) = self.passed;
        let passed = before + self.source.source_len(&self.block[from..self.start]);
        self.passed = (self.start, passed);
        // A place can be inexact, but the end is not.
        if self.ended && self.start == self.end {
            self.source.bytes_read()
        } else {
            passed.min(self.source.bytes_read())
        }
    }

    /// Why the tokenizer could not read an event from here.
    #[cold]
    pub(crate) fn read_error(&self, error: quick_xml::Error) -> Error {
        match &self.failure {
            // The limit may have cut the last character.
            Some(_) if self.source.bytes_read() > self.limit as u64 => {
                Error::InputLimit { limit: self.limit }
            }
            Some(error) => Error::Encoding(error.clone()),
            None => Error::of_tokenizer(error),
        }
    }

    /// The place after `text` of the block, which follows `position`.
    fn after(&self, position: DocumentPosition, text: &[u8]) -> DocumentPosition {
        let bytes = self.source.source_len(text);
        DocumentPosition::new(
            position.byte_offset().saturating_add(bytes),
            position.after(text).line(),
        )
    }

    /// Where the current event starts. Only blocks that were read to their
    /// end are counted on the way, so events carry no position.
    pub(crate) fn event_position(&self) -> DocumentPosition {
        match self.event {
            EventStart::InBlock(at) => self.after(self.front, &self.block[..at]),
            EventStart::Earlier(position) => position,
        }
    }

    /// Empty the block, whose bytes are all consumed.
    fn leave_block(&mut self) {
        let mut position = self.front;
        let mut counted = 0;
        if let EventStart::InBlock(at) = self.event {
            position = self.after(position, &self.block[..at]);
            counted = at;
            self.event = EventStart::Earlier(position);
        }
        self.front = self.after(position, &self.block[counted..self.end]);
        self.passed = (0, self.front.byte_offset());
        self.block.copy_within(self.end..self.end + self.cut, 0);
        self.start = 0;
        self.end = 0;
    }

    /// Let the first event start after a byte order mark, which the
    /// tokenizer skips. The source never divides it.
    fn skip_mark(&mut self) {
        if self.front == DocumentPosition::START
            && self.block[..self.end].starts_with(BYTE_ORDER_MARK)
        {
            self.event = EventStart::InBlock(BYTE_ORDER_MARK.len());
        }
    }
}

impl<R: AsyncRead + Unpin> XmlInput<R> {
    /// Read until there is text to give or the source has ended.
    #[cold]
    fn poll_refill(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.start == self.end && !self.ended && self.wrong.is_none() {
            if self.end > 0 {
                self.leave_block();
            }
            let mut room = ReadBuf::new(&mut self.block[self.cut..]);
            match ready!(self.source.poll_read(cx, &mut room)) {
                Ok(()) => {}
                Err(ReadError::Io(error)) => return Poll::Ready(Err(error)),
                Err(ReadError::Encoding(error)) => {
                    self.wrong = Some(error);
                    break;
                }
            }
            let read = room.filled().len();
            self.ended = read == 0;
            self.is_decoded = self.source.needed_room() > 1;
            self.check_characters(self.cut + read);
            self.skip_mark();
        }
        if self.start == self.end && self.wrong.is_some() {
            self.failure.clone_from(&self.wrong);
            return Poll::Ready(Err(io::Error::other("undecodable XML input")));
        }
        Poll::Ready(Ok(()))
    }

    /// Let the block end with the last whole character of its `filled` bytes,
    /// before any that is wrong. The source checks UTF-8 no more than this.
    fn check_characters(&mut self, filled: usize) {
        let checked = std::str::from_utf8(&self.block[..filled]).map(str::len);
        self.end = checked.unwrap_or_else(|error| error.valid_up_to());
        self.cut = filled - self.end;
        if let Err(error) = checked
            && (error.error_len().is_some() || self.ended)
        {
            let place = self.after(self.front, &self.block[..self.end]);
            self.cut = 0;
            self.wrong = Some(EncodingError::Malformed {
                encoding: CharacterEncoding::UTF_8,
                byte_offset: place.byte_offset(),
                line: place.line(),
            });
        }
    }
}

impl<R: AsyncRead + Unpin> AsyncBufRead for XmlInput<R> {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<&[u8]>> {
        let this = self.get_mut();
        if this.start == this.end {
            ready!(this.poll_refill(cx))?;
        }
        Poll::Ready(Ok(&this.block[this.start..this.end]))
    }

    fn consume(mut self: Pin<&mut Self>, amount: usize) {
        self.start += amount;
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for XmlInput<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let bytes = ready!(self.as_mut().poll_fill_buf(cx))?;
        let count = bytes.len().min(buffer.remaining());
        buffer.put_slice(&bytes[..count]);
        self.consume(count);
        Poll::Ready(Ok(()))
    }
}
