//! Incremental tokenization of an HTML byte stream into element events.

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::{BufferQueue, Tokenizer, TokenizerOpts};
use tokio::io::{AsyncRead, AsyncReadExt};

use super::event::HtmlEvent;
use super::sink::EventSink;
use crate::{ByteLimit, Error};

/// Input is read on demand in slices of this size.
const READ_AHEAD: usize = 8192;

/// The longest incomplete UTF-8 sequence carried between slices.
const UTF8_CARRY: usize = 3;

/// Reads one HTML document and hands out its element events one at a time.
///
/// bounded: one input slice, an incomplete UTF-8 sequence, the tokenizer's
/// current token, and the events of one tag.
pub(crate) struct HtmlTokens<R> {
    source: R,
    tokenizer: Tokenizer<EventSink>,
    input: BufferQueue,
    // bounded: one input slice.
    slice: Box<[u8; READ_AHEAD]>,
    // bounded: at most UTF8_CARRY bytes of a split character.
    carry: Vec<u8>,
    read: usize,
    limit: ByteLimit,
    ended: bool,
}

impl<R: AsyncRead + Unpin> HtmlTokens<R> {
    pub(crate) fn new(source: R, limit: ByteLimit) -> Self {
        Self {
            source,
            tokenizer: Tokenizer::new(EventSink::default(), TokenizerOpts::default()),
            input: BufferQueue::default(),
            slice: Box::new([0; READ_AHEAD]),
            carry: Vec::with_capacity(UTF8_CARRY + READ_AHEAD),
            read: 0,
            limit,
            ended: false,
        }
    }

    /// The next element event, or `None` after the last one.
    pub(crate) async fn next(&mut self) -> Result<Option<HtmlEvent>, Error> {
        loop {
            if let Some(event) = self.tokenizer.sink.pop() {
                return Ok(Some(event));
            }
            if self.ended {
                return Ok(None);
            }
            if !self.input.is_empty() {
                // Runs to the next tag, or until the input is used up.
                let _ = self.tokenizer.feed(&self.input);
                continue;
            }
            let count = self.source.read(&mut self.slice[..]).await?;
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
            self.carry.extend_from_slice(&self.slice[..count]);
            self.decode();
        }
    }

    /// Move the complete UTF-8 prefix of the carried bytes into the input.
    ///
    /// Invalid sequences become U+FFFD, as in HTML decoding.
    fn decode(&mut self) {
        let mut text = String::with_capacity(self.carry.len());
        let mut rest = &self.carry[..];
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
        let remainder = rest.len();
        let consumed = self.carry.len() - remainder;
        self.carry.drain(..consumed);
        if !text.is_empty() {
            self.input.push_back(StrTendril::from(text));
        }
    }

    fn end(&mut self) {
        if !self.carry.is_empty() {
            self.carry.clear();
            self.input
                .push_back(StrTendril::from_char(char::REPLACEMENT_CHARACTER));
        }
        self.tokenizer.sink.begin_ending();
        while !self.input.is_empty() {
            let _ = self.tokenizer.feed(&self.input);
        }
        self.tokenizer.end();
        self.ended = true;
    }
}
