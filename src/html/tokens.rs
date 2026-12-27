//! Incremental tokenization of an HTML byte stream into element events.

use html5ever::tokenizer::{Tokenizer, TokenizerOpts};
use rdf_structural_model::DocumentPosition;
use tokio::io::{AsyncRead, AsyncReadExt};

use super::attribute_count::MAX_ATTRIBUTES;
use super::event::HtmlEvent;
use super::input::{Piece, Place};
use super::sink::EventSink;
use crate::budget::Window;
use crate::input::BYTE_ORDER_MARK;
use crate::{Config, Error};
use xml_input::CharacterEncoding;

/// The html5ever tokenizer with the buffers it consumes.
///
/// html5ever buffers text in `StrTendril`, whose reference count is not
/// atomic, so the tokenizer is not `Send` by itself.
struct Lexer {
    tokenizer: Tokenizer<EventSink>,
}

// SAFETY: A `StrTendril` is `!Send` only because clones that share one buffer
// count references without atomics. Every tendril the tokenizer creates
// lives inside this `Lexer`: the sink copies each token's text into a
// `String` and drops the tendril before `feed` returns, the sink's own input
// is part of the tokenizer, and no tendril is ever handed out. `Lexer` owns
// all clones of its buffers, so moving it to another thread moves every
// reference to them together, and no two threads can touch one count.
unsafe impl Send for Lexer {}

impl Lexer {
    fn sink(&self) -> &EventSink {
        &self.tokenizer.sink
    }

    /// Run to the next tag, or until the input is used up.
    fn feed(&self) {
        let _ = self.tokenizer.feed(self.sink().queue());
    }
}

/// Reads one HTML document and hands out its element events one at a time.
///
/// bounded: one input buffer and one decoded piece of it, the tokenizer's
/// current token, and the events of one tag.
pub(crate) struct HtmlTokens<R> {
    source: R,
    lexer: Lexer,
    input: Window,
    /// The undecoded part of `input`.
    unread: std::ops::Range<usize>,
    /// The bytes the source may still deliver.
    allowed: usize,
    limit: usize,
    /// Nothing was handed to the tokenizer yet.
    opening: bool,
    /// The source has more bytes than allowed.
    exceeded: bool,
    ended: bool,
    /// Whether the caller did not say that the document is in another encoding.
    is_utf8: bool,
    /// Where the token of the last event starts.
    place: Place,
}

impl<R: AsyncRead + Unpin> HtmlTokens<R> {
    /// The most input that the tokenizer gets at once.
    const PIECE_BYTES: usize = 8192;

    pub(crate) fn new(source: R, config: &Config, input: Vec<u8>) -> Self {
        let options = TokenizerOpts {
            // It would discard a mark at the start of every piece.
            discard_bom: false,
            ..TokenizerOpts::default()
        };
        let limit = config.max_bytes.get();
        Self {
            source,
            lexer: Lexer {
                tokenizer: Tokenizer::new(EventSink::new(config.max_depth.get()), options),
            },
            input: Window::new(config.memory, input),
            unread: 0..0,
            allowed: limit,
            limit,
            opening: true,
            exceeded: false,
            ended: false,
            is_utf8: config
                .encoding
                .is_none_or(|encoding| encoding == CharacterEncoding::UTF_8),
            place: Place::InPiece(0),
        }
    }

    /// The input buffer; what it holds is room for the next document.
    pub(crate) fn into_input(self) -> Vec<u8> {
        self.input.bytes
    }

    /// Where the token of the last event starts, or the one that failed.
    pub(crate) fn position(&self) -> DocumentPosition {
        self.lexer.sink().position(self.place)
    }

    /// The bytes of the document in complete tokens.
    pub(crate) fn consumed(&self) -> u64 {
        self.lexer.sink().consumed()
    }

    /// The next element event, or `None` after the last one.
    ///
    /// Dropping the pending future loses nothing: it waits only for the
    /// source, before it takes any byte from it.
    pub(crate) async fn next(&mut self) -> Result<Option<HtmlEvent>, Error> {
        loop {
            if let Some((event, place)) = self.lexer.sink().pop() {
                self.place = place;
                return Ok(Some(event));
            }
            self.place = self.lexer.sink().start();
            if self.lexer.sink().exceeded() {
                return Err(Error::AttributeLimit {
                    limit: MAX_ATTRIBUTES,
                });
            }
            if self.ended {
                return Ok(None);
            }
            if !self.lexer.sink().queue().is_empty() {
                self.lexer.feed();
                continue;
            }
            if self.next_piece() {
                continue;
            }
            if self.exceeded {
                self.lexer.sink().leave_piece();
                self.place = self.lexer.sink().start();
                return Err(if self.lexer.sink().exceeded() {
                    Error::AttributeLimit {
                        limit: MAX_ATTRIBUTES,
                    }
                } else {
                    Error::InputLimit { limit: self.limit }
                });
            }
            self.read().await?;
        }
    }

    /// Read more input behind the unread part, a split character.
    async fn read(&mut self) -> Result<(), Error> {
        if !self.is_utf8 {
            return Err(Error::Unsupported("HTML in another encoding than UTF-8"));
        }
        let kept = self.unread.len();
        self.input.bytes.copy_within(self.unread.clone(), 0);
        self.unread = 0..kept;
        let room = &mut self.input.sized(kept)[kept..];
        let size = room.len();
        let count = self.source.read(room).await?;
        if count == size {
            self.input.filled();
        }
        if count == 0 {
            self.end();
            return Ok(());
        }
        self.exceeded = count > self.allowed;
        let count = count.min(self.allowed);
        self.allowed -= count;
        self.unread.end += count;
        Ok(())
    }

    /// Hand the tokenizer the next piece of the unread input. Returns false
    /// when that needs more input.
    ///
    /// Invalid sequences become U+FFFD, as in HTML decoding.
    fn next_piece(&mut self) -> bool {
        let bytes = &self.input.bytes[self.unread.clone()];
        let sink = self.lexer.sink();
        if self.opening && bytes.starts_with(BYTE_ORDER_MARK) {
            self.opening = false;
            sink.skip(BYTE_ORDER_MARK.len());
            self.unread.start += BYTE_ORDER_MARK.len();
            return true;
        }
        let piece = &bytes[..bytes.len().min(Self::PIECE_BYTES)];
        let (piece, length) = match std::str::from_utf8(piece) {
            Ok("") => return false,
            Ok(text) => (Piece::Text(text), text.len()),
            Err(error) => match (error.valid_up_to(), error.error_len()) {
                (0, None) => return false,
                (0, Some(length)) => (Piece::Replaced(length), length),
                (valid, _) => {
                    let text = std::str::from_utf8(&piece[..valid]).expect("validated prefix");
                    (Piece::Text(text), valid)
                }
            },
        };
        sink.next_piece(&piece);
        self.opening = false;
        self.unread.start += length;
        true
    }

    fn end(&mut self) {
        let sink = self.lexer.sink();
        if !self.unread.is_empty() {
            sink.next_piece(&Piece::Replaced(self.unread.len()));
            self.unread = 0..0;
        }
        while !sink.queue().is_empty() {
            self.lexer.feed();
        }
        sink.end_input();
        self.lexer.tokenizer.end();
        self.ended = true;
    }
}
