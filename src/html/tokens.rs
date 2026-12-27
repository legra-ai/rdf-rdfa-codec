//! Incremental tokenization of an HTML byte stream into element events.

use html5ever::tokenizer::{Tokenizer, TokenizerOpts};
use rdf_structural_model::DocumentPosition;
use tokio::io::AsyncRead;

use super::attribute_count::MAX_ATTRIBUTES;
use super::event::HtmlEvent;
use super::input::Place;
use super::sink::EventSink;
use super::source::HtmlSource;
use crate::budget::Window;
use crate::input::BYTE_ORDER_MARK;
use crate::{Config, Error};
use xml_input::{CharacterEncoding, EncodingError};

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
    source: HtmlSource<R>,
    lexer: Lexer,
    input: Window,
    /// The undecoded part of `input`.
    unread: std::ops::Range<usize>,
    limit: usize,
    /// Nothing was handed to the tokenizer yet.
    opening: bool,
    ended: bool,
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
            source: HtmlSource::new(source, config.encoding, limit),
            lexer: Lexer {
                tokenizer: Tokenizer::new(EventSink::new(config.max_depth.get()), options),
            },
            input: Window::new(config.memory, input),
            unread: 0..0,
            limit,
            opening: true,
            ended: false,
            place: Place::InPiece(0),
        }
    }

    /// The input buffer; what it holds is room for the next document.
    pub(crate) fn into_input(self) -> Vec<u8> {
        self.input.bytes
    }

    /// Where the token of the last event starts, or the one that failed.
    pub(crate) fn position(&self) -> DocumentPosition {
        self.position_of(self.place)
    }

    fn position_of(&self, place: Place) -> DocumentPosition {
        let sink = self.lexer.sink();
        sink.position(place, |text| self.source.source_len(text))
    }

    /// The bytes of the document in complete tokens.
    pub(crate) fn consumed(&self) -> u64 {
        if self.source.is_decoded() {
            self.position_of(self.lexer.sink().start()).byte_offset()
        } else {
            self.lexer.sink().consumed()
        }
    }

    /// The encoding in which the page is read, once that is known.
    pub(crate) fn encoding(&self) -> Option<CharacterEncoding> {
        self.source.encoding()
    }

    /// The name of the encoding in the page, as far as it was read.
    pub(crate) fn declared_encoding(&self) -> Option<&str> {
        self.source.declared()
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
            if !self.next_piece()? {
                self.read().await?;
            }
        }
    }

    /// Read more input behind the unread part, a split character.
    async fn read(&mut self) -> Result<(), Error> {
        let kept = self.unread.len();
        self.input.bytes.copy_within(self.unread.clone(), 0);
        self.unread = 0..kept;
        let room = &mut self.input.sized(kept)[kept..];
        let size = room.len();
        let count = match self.source.read(room).await {
            Ok(count) => count,
            Err(error) => return Err(self.after_text(error)),
        };
        if count == size {
            self.input.filled();
        }
        self.unread.end += count;
        if count == 0 {
            if self.source.is_too_long() {
                let limit = self.limit;
                return Err(self.after_text(Error::InputLimit { limit }));
            }
            if kept > 0 {
                return Err(self.malformed());
            }
            self.end();
        }
        Ok(())
    }

    /// Hand the tokenizer the next piece of the unread input. Returns false
    /// when that needs more input.
    fn next_piece(&mut self) -> Result<bool, Error> {
        let bytes = &self.input.bytes[self.unread.clone()];
        let sink = self.lexer.sink();
        let len = |text: &[u8]| self.source.source_len(text);
        if self.opening && bytes.starts_with(BYTE_ORDER_MARK) {
            self.opening = false;
            sink.skip(len(BYTE_ORDER_MARK));
            self.unread.start += BYTE_ORDER_MARK.len();
            return Ok(true);
        }
        let piece = &bytes[..bytes.len().min(Self::PIECE_BYTES)];
        let text = match std::str::from_utf8(piece) {
            Ok("") => return Ok(false),
            Ok(text) => text,
            Err(error) => match (error.valid_up_to(), error.error_len()) {
                (0, None) => return Ok(false),
                (0, Some(_)) => return Err(self.malformed()),
                (valid, _) => std::str::from_utf8(&piece[..valid]).expect("validated prefix"),
            },
        };
        sink.next_piece(text, len);
        self.opening = false;
        self.unread.start += text.len();
        Ok(true)
    }

    /// The first unread byte is no UTF-8. The source does not check a page
    /// in UTF-8, and gives no other text that is not.
    #[cold]
    fn malformed(&mut self) -> Error {
        self.leave_piece();
        let place = self.lexer.sink().front();
        self.after_text(Error::Encoding(EncodingError::Malformed {
            encoding: CharacterEncoding::UTF_8,
            byte_offset: place.byte_offset(),
            line: place.line(),
        }))
    }

    /// The error that ends the document, once the text before it is read: an
    /// unfinished tag can have too many attributes.
    #[cold]
    fn after_text(&mut self, error: Error) -> Error {
        self.leave_piece();
        self.place = self.lexer.sink().start();
        if self.lexer.sink().exceeded() && !matches!(error, Error::Io(_)) {
            return Error::AttributeLimit {
                limit: MAX_ATTRIBUTES,
            };
        }
        error
    }

    fn leave_piece(&self) {
        let sink = self.lexer.sink();
        sink.leave_piece(|text| self.source.source_len(text));
    }

    fn end(&mut self) {
        let sink = self.lexer.sink();
        while !sink.queue().is_empty() {
            self.lexer.feed();
        }
        sink.end_input(|text| self.source.source_len(text));
        self.lexer.tokenizer.end();
        self.ended = true;
    }
}
