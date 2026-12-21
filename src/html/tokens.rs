//! Incremental tokenization of an HTML byte stream into element events.

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tokenizer, TokenizerOpts};
use tokio::io::{AsyncRead, AsyncReadExt};

use super::event::HtmlEvent;
use super::sink::EventSink;
use crate::budget::{MemoryPlan, Window};
use crate::{ByteLimit, Error};

/// The html5ever tokenizer with the buffer it consumes.
///
/// html5ever buffers text in `StrTendril`, whose reference count is not
/// atomic, so the tokenizer is not `Send` by itself.
struct Lexer {
    tokenizer: Tokenizer<EventSink>,
    input: BufferQueue,
}

// SAFETY: A `StrTendril` is `!Send` only because clones that share one buffer
// count references without atomics. Every tendril the tokenizer creates
// lives inside this `Lexer`: the sink copies each token's text into a
// `String` and drops the tendril before `feed` returns, and no tendril is
// ever handed out. `Lexer` owns all clones of its buffers, so moving it to
// another thread moves every reference to them together, and no two threads
// can touch one count.
unsafe impl Send for Lexer {}

/// Reads one HTML document and hands out its element events one at a time.
///
/// bounded: one input buffer and its decoded text, the tokenizer's current
/// token, and the events of one tag.
pub(crate) struct HtmlTokens<R> {
    source: R,
    lexer: Lexer,
    input: Window,
    /// The bytes of a split character at the front of `input`, at most
    /// three, which the next read completes.
    carried: usize,
    read: usize,
    limit: ByteLimit,
    ended: bool,
}

impl<R: AsyncRead + Unpin> HtmlTokens<R> {
    pub(crate) fn new(source: R, limit: ByteLimit, plan: MemoryPlan, input: Vec<u8>) -> Self {
        Self {
            source,
            lexer: Lexer {
                tokenizer: Tokenizer::new(EventSink::default(), TokenizerOpts::default()),
                input: BufferQueue::default(),
            },
            input: Window::new(plan, input),
            carried: 0,
            read: 0,
            limit,
            ended: false,
        }
    }

    /// The input buffer; what it holds is room for the next document.
    pub(crate) fn into_input(self) -> Vec<u8> {
        self.input.bytes
    }

    /// The next element event, or `None` after the last one.
    pub(crate) async fn next(&mut self) -> Result<Option<HtmlEvent>, Error> {
        loop {
            if let Some(event) = self.lexer.tokenizer.sink.pop() {
                return Ok(Some(event));
            }
            if self.ended {
                return Ok(None);
            }
            if !self.lexer.input.is_empty() {
                // Runs to the next tag, or until the input is used up.
                let _ = self.lexer.tokenizer.feed(&self.lexer.input);
                continue;
            }
            let room = &mut self.input.sized(self.carried)[self.carried..];
            let size = room.len();
            let count = self.source.read(room).await?;
            if count == size {
                self.input.filled();
            }
            if count == 0 {
                self.end();
                continue;
            }
            self.read = self.read.saturating_add(count);
            if self.read > self.limit.get() {
                return Err(Error::InputLimit {
                    limit: self.limit.get(),
                });
            }
            self.decode(self.carried + count);
        }
    }

    /// Hand the complete UTF-8 prefix of the first `end` buffered bytes to
    /// the tokenizer, and carry the rest.
    ///
    /// Invalid sequences become U+FFFD, as in HTML decoding.
    fn decode(&mut self, end: usize) {
        let mut text = String::with_capacity(end);
        let mut rest = &self.input.bytes[..end];
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    rest = &[];
                    break;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    text.push_str(std::str::from_utf8(valid).expect("validated prefix"));
                    match error.error_len() {
                        Some(length) => {
                            text.push(char::REPLACEMENT_CHARACTER);
                            rest = &after[length..];
                        }
                        None => {
                            rest = after;
                            break;
                        }
                    }
                }
            }
        }
        self.carried = rest.len();
        self.input.bytes.copy_within(end - self.carried..end, 0);
        if !text.is_empty() {
            self.lexer.input.push_back(StrTendril::from(text));
        }
    }

    fn end(&mut self) {
        if self.carried > 0 {
            self.carried = 0;
            self.lexer
                .input
                .push_back(StrTendril::from_char(char::REPLACEMENT_CHARACTER));
        }
        self.lexer.tokenizer.sink.begin_ending();
        while !self.lexer.input.is_empty() {
            let _ = self.lexer.tokenizer.feed(&self.lexer.input);
        }
        self.lexer.tokenizer.end();
        self.ended = true;
    }
}
