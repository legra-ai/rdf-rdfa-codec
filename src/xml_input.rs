//! The buffered, bounded input of the XML tokenizer.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use rdf_structural_model::DocumentPosition;
use tokio::io::{AsyncBufRead, AsyncRead, ReadBuf};

/// The UTF-8 byte order mark, which may open a document.
pub(crate) const BYTE_ORDER_MARK: &[u8] = b"\xef\xbb\xbf";

/// Where the current event starts.
enum EventStart {
    /// At this index of the block.
    InBlock(usize),
    /// In a block that has been replaced since.
    Earlier(DocumentPosition),
}

/// Reads the source ahead by at most one block and never takes more than
/// one byte beyond the document limit from it.
pub(crate) struct XmlInput<R> {
    source: R,
    // bounded: one read-ahead block of the memory budget.
    block: Vec<u8>,
    start: usize,
    end: usize,
    /// The document position of the block's first byte.
    front: DocumentPosition,
    event: EventStart,
    /// Bytes the source may still deliver.
    unread: u64,
    /// Whether the source reported its end.
    ended: bool,
}

impl<R> XmlInput<R> {
    /// Read `source` ahead by blocks of `size` bytes. A document of more
    /// than `limit` bytes shows by [`Self::consumed`].
    pub(crate) fn new(source: R, size: usize, limit: usize) -> Self {
        Self {
            source,
            block: vec![0; size],
            start: 0,
            end: 0,
            front: DocumentPosition::START,
            event: EventStart::InBlock(0),
            unread: (limit as u64).saturating_add(1),
            ended: false,
        }
    }

    pub(crate) fn into_inner(self) -> R {
        self.source
    }

    /// Mark that the next event starts here.
    pub(crate) const fn begin(&mut self) {
        self.event = EventStart::InBlock(self.start);
    }

    /// The number of bytes the tokenizer has consumed, at most one more than
    /// the document limit.
    pub(crate) const fn consumed(&self) -> u64 {
        self.front.byte_offset() + self.start as u64
    }

    /// Where the current event starts. Only blocks that were read to their
    /// end are counted on the way, so events carry no position.
    pub(crate) fn event_position(&self) -> DocumentPosition {
        match self.event {
            EventStart::InBlock(at) => self.front.after(&self.block[..at]),
            EventStart::Earlier(position) => position,
        }
    }

    /// Empty the block, whose bytes are all consumed.
    fn leave_block(&mut self) {
        let mut position = self.front;
        let mut counted = 0;
        if let EventStart::InBlock(at) = self.event {
            position = position.after(&self.block[..at]);
            counted = at;
            self.event = EventStart::Earlier(position);
        }
        self.front = position.after(&self.block[counted..self.end]);
        self.start = 0;
        self.end = 0;
    }

    /// Whether the document has begun with a part of a byte order mark. The
    /// tokenizer recognises the mark only as a whole.
    fn may_open_with_mark(&self) -> bool {
        self.start == 0
            && (1..BYTE_ORDER_MARK.len()).contains(&self.end)
            && self.unread > 0
            && !self.ended
            && self.front == DocumentPosition::START
            && BYTE_ORDER_MARK.starts_with(&self.block[..self.end])
    }

    /// Let the first event start after a byte order mark, which the
    /// tokenizer skips.
    fn skip_mark(&mut self) {
        if self.front == DocumentPosition::START
            && self.block[..self.end].starts_with(BYTE_ORDER_MARK)
        {
            self.event = EventStart::InBlock(BYTE_ORDER_MARK.len());
        }
    }
}

impl<R: AsyncRead + Unpin> XmlInput<R> {
    /// Read until there are bytes to give or the source has ended. The
    /// start of the document is read on past a divided byte order mark.
    #[cold]
    fn poll_refill(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self;
        if this.start == this.end && this.end > 0 && this.unread > 0 {
            this.leave_block();
        }
        while this.start == this.end && this.unread > 0 && !this.ended || this.may_open_with_mark()
        {
            let free = this.block.len() - this.end;
            let free = usize::try_from(this.unread).map_or(free, |unread| unread.min(free));
            let mut block = ReadBuf::new(&mut this.block[this.end..this.end + free]);
            ready!(Pin::new(&mut this.source).poll_read(cx, &mut block))?;
            let filled = block.filled().len();
            this.ended = filled == 0;
            this.end += filled;
            this.unread -= filled as u64;
            this.skip_mark();
        }
        Poll::Ready(Ok(()))
    }
}

impl<R: AsyncRead + Unpin> AsyncBufRead for XmlInput<R> {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<&[u8]>> {
        let this = self.get_mut();
        // A byte order mark can only be incomplete before any byte is taken.
        if this.start == this.end || this.start == 0 {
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
