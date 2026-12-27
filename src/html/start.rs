//! The bytes of an HTML page, and what the first of them say.

use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, ready};

use tokio::io::{AsyncRead, ReadBuf};
use xml_input::{CharacterEncoding, EncodingError};

use super::prescan::Prescan;
use crate::input::BYTE_ORDER_MARK;

/// Which byte of a UTF-16 character comes first.
#[derive(Clone, Copy)]
enum ByteOrder {
    Big,
    Little,
}

/// Reads the bytes of a page within the document limit, and notes the
/// encoding that the first of them name.
pub(super) struct Start<R> {
    source: R,
    /// The first bytes, until what they name is noted and they are given.
    // bounded: `Prescan::LEN`.
    head: Vec<u8>,
    /// How many of them need not be looked at again.
    scanned: usize,
    /// How many of them are given.
    given: usize,
    /// Whether the text is in UTF-16.
    is_utf16: bool,
    /// Whether nothing more is to be noted.
    noted: bool,
    /// The name of the encoding in the page.
    declared: Option<Box<str>>,
    /// The bytes the source may still deliver.
    allowed: usize,
    is_too_long: bool,
    ended: bool,
    /// A failure of the source behind the first bytes.
    failure: Option<io::Error>,
}

impl<R> Start<R> {
    pub(super) const fn new(source: R, limit: usize) -> Self {
        Self {
            source,
            head: Vec::new(),
            scanned: 0,
            given: 0,
            is_utf16: false,
            noted: false,
            declared: None,
            allowed: limit,
            is_too_long: false,
            ended: false,
            failure: None,
        }
    }

    /// The name of the encoding in the page, as far as it was read.
    pub(super) fn declared(&self) -> Option<&str> {
        self.declared.as_deref()
    }

    /// Whether the page has more bytes than allowed. It seems to end there.
    pub(super) const fn is_too_long(&self) -> bool {
        self.is_too_long
    }

    /// Whether the limit leaves less than what a byte order mark takes.
    pub(super) const fn is_cut_in_mark(&self) -> bool {
        self.is_too_long && self.head.len() < BYTE_ORDER_MARK.len()
    }

    /// The page is in UTF-16, whatever its byte order.
    pub(super) const fn in_utf16(mut self) -> Self {
        self.is_utf16 = true;
        self
    }

    /// The encoding of the page, once its first bytes tell it: a byte order
    /// mark, which the decoder looks at too, or a name, or neither.
    pub(super) fn encoding(&mut self) -> Option<Result<CharacterEncoding, EncodingError>> {
        let complete = self.is_complete();
        if self.head.len() < BYTE_ORDER_MARK.len() && !complete {
            return None;
        }
        if self.has_mark() {
            self.note();
            return Some(Ok(CharacterEncoding::UTF_8));
        }
        let Some(named) = Prescan::of(&self.head, &mut self.scanned, complete) else {
            self.noted = complete;
            return complete.then_some(Ok(CharacterEncoding::UTF_8));
        };
        self.noted = true;
        self.declared = Some(named.name.into());
        Some(match named.label {
            Some(label) => label.encoding(named.name),
            None => Ok(CharacterEncoding::UTF_8),
        })
    }

    /// Whether there are no more first bytes to look at.
    const fn is_complete(&self) -> bool {
        self.head.len() == Prescan::LEN || self.ended || self.failure.is_some()
    }

    fn has_mark(&self) -> bool {
        self.byte_order_by_mark().is_some() || self.head.starts_with(BYTE_ORDER_MARK)
    }

    fn byte_order_by_mark(&self) -> Option<ByteOrder> {
        match self.head[..] {
            [0xFE, 0xFF, ..] => Some(ByteOrder::Big),
            [0xFF, 0xFE, ..] => Some(ByteOrder::Little),
            _ => None,
        }
    }

    /// Notes the name in the first bytes of a page whose encoding is known
    /// without it.
    fn note(&mut self) {
        let complete = self.is_complete();
        if self.head.len() < BYTE_ORDER_MARK.len() && !complete {
            return;
        }
        let order = self.byte_order_by_mark().or_else(|| {
            // The mark of UTF-8 outranks the caller.
            let is_utf16 = self.is_utf16 && !self.head.starts_with(BYTE_ORDER_MARK);
            is_utf16.then_some(match self.head[..] {
                [first, 0, ..] if first != 0 => ByteOrder::Little,
                _ => ByteOrder::Big,
            })
        });
        let named = match order {
            Some(order) => Prescan::of(&order.ascii(&self.head), &mut self.scanned, complete)
                .map(|named| named.name.into()),
            None => {
                let head = self.head.strip_prefix(BYTE_ORDER_MARK);
                Prescan::of(head.unwrap_or(&self.head), &mut self.scanned, complete)
                    .map(|named| named.name.into())
            }
        };
        self.noted = complete || named.is_some();
        self.declared = named;
    }
}

impl ByteOrder {
    /// The UTF-16 text in `bytes`, with a byte that is no ASCII for every
    /// other character.
    fn ascii(self, bytes: &[u8]) -> Vec<u8> {
        let units = bytes.as_chunks().0.iter().map(|unit| match self {
            Self::Big => u16::from_be_bytes(*unit),
            Self::Little => u16::from_le_bytes(*unit),
        });
        // The mark is no part of the text.
        units
            .filter(|unit| *unit != 0xFEFF)
            .map(|unit| u8::try_from(unit).unwrap_or(0xFF))
            .collect()
    }
}

impl<R: AsyncRead + Unpin> Start<R> {
    /// Reads more of the first bytes and holds them. Dropping the pending
    /// future loses nothing.
    pub(super) async fn hold(&mut self) {
        poll_fn(|cx| {
            let mut room = [0; Prescan::LEN];
            let mut buffer = ReadBuf::new(&mut room[self.head.len()..]);
            let result = ready!(self.poll_source(cx, &mut buffer));
            self.head.extend_from_slice(buffer.filled());
            self.failure = result.err();
            Poll::Ready(())
        })
        .await;
    }

    /// Reads the source within the limit.
    fn poll_source(
        &mut self,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.is_too_long {
            self.ended = true;
            return Poll::Ready(Ok(()));
        }
        let start = buffer.filled().len();
        ready!(Pin::new(&mut self.source).poll_read(cx, buffer))?;
        let count = buffer.filled().len() - start;
        self.is_too_long = count > self.allowed;
        let count = count.min(self.allowed);
        buffer.set_filled(start + count);
        self.allowed -= count;
        self.ended = count == 0;
        Poll::Ready(Ok(()))
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Start<R> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let held = &this.head[this.given..];
        if !held.is_empty() {
            let count = held.len().min(buffer.remaining());
            buffer.put_slice(&held[..count]);
            this.given += count;
        } else if let Some(failure) = this.failure.take() {
            return Poll::Ready(Err(failure));
        } else {
            let start = buffer.filled().len();
            ready!(this.poll_source(cx, buffer))?;
            if !this.noted {
                let new = &buffer.filled()[start..];
                let count = new.len().min(Prescan::LEN - this.head.len());
                this.head.extend_from_slice(&new[..count]);
                this.given = this.head.len();
                this.note();
            }
        }
        if this.noted && this.given == this.head.len() {
            this.head = Vec::new();
            this.given = 0;
        }
        Poll::Ready(Ok(()))
    }
}
