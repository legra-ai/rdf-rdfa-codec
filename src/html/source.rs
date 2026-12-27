//! The text of an HTML page in UTF-8, whatever encoding it is in.

use std::future::poll_fn;

use tokio::io::{AsyncRead, ReadBuf};
use xml_input::{CharacterEncoding, EncodingError, ReadError, Utf8Source};

use super::label::Label;
use super::start::Start;
use crate::Error;

/// Reads a page and decodes it. A byte order mark tells the encoding, else
/// the caller, else the page itself, else it is UTF-8.
pub(super) struct HtmlSource<R> {
    state: State<R>,
    limit: usize,
}

enum State<R> {
    /// The first bytes have to tell the encoding.
    Opening(Start<R>),
    Text(Utf8Source<Start<R>>),
    /// The page names an encoding that cannot be read.
    Refused(Start<R>, EncodingError),
    /// Between two of the others.
    Changing,
}

impl<R: AsyncRead + Unpin> HtmlSource<R> {
    /// Reads at most `limit` bytes of `source`, of which the caller may know
    /// the encoding.
    pub(super) fn new(source: R, encoding: Option<CharacterEncoding>, limit: usize) -> Self {
        let start = Start::new(source, limit);
        let state = match encoding.map(Label::of_caller) {
            None => State::Opening(start),
            Some(encoding) => State::text(
                if Label::is_utf16(encoding) {
                    start.in_utf16()
                } else {
                    start
                },
                encoding,
            ),
        };
        Self { state, limit }
    }

    /// The encoding in which the page is read, once that is known.
    pub(super) fn encoding(&self) -> Option<CharacterEncoding> {
        match &self.state {
            State::Text(text) => text.encoding(),
            _ => None,
        }
    }

    /// The name of the encoding in the page, as far as it was read.
    pub(super) fn declared(&self) -> Option<&str> {
        self.state.start()?.declared()
    }

    /// Whether the text has other bytes than the page.
    pub(super) const fn is_decoded(&self) -> bool {
        match &self.state {
            State::Text(text) => text.needed_room() > 1,
            _ => false,
        }
    }

    /// How many bytes of the page gave `text`.
    pub(super) fn source_len(&self, text: &[u8]) -> u64 {
        match &self.state {
            State::Text(source) => source.source_len(text),
            _ => text.len() as u64,
        }
    }

    /// Whether the page was found to have more bytes than allowed.
    pub(super) fn is_too_long(&self) -> bool {
        self.state.start().is_some_and(Start::is_too_long)
    }

    /// Reads more text into `room`; no byte is the end of the page. Bytes in
    /// UTF-8 are not checked.
    ///
    /// Dropping the pending future loses nothing.
    pub(super) async fn read(&mut self, room: &mut [u8]) -> Result<usize, Error> {
        while let State::Opening(start) = &mut self.state {
            if start.is_cut_in_mark() {
                return Err(Error::InputLimit { limit: self.limit });
            }
            match start.encoding() {
                None => start.hold().await,
                Some(encoding) => self.state.settle(encoding),
            }
        }
        let text = match &mut self.state {
            State::Text(text) => text,
            State::Refused(_, error) => return Err(error.clone().into()),
            State::Opening(_) | State::Changing => return Err(Error::Failed),
        };
        let mut buffer = ReadBuf::new(room);
        let result = poll_fn(|cx| text.poll_read(cx, &mut buffer)).await;
        let read = buffer.filled().len();
        match result {
            Ok(()) if read > 0 => Ok(read),
            Err(ReadError::Io(error)) => Err(error.into()),
            // The limit may have cut the last character.
            _ if self.is_too_long() => Err(Error::InputLimit { limit: self.limit }),
            Ok(()) => Ok(0),
            Err(ReadError::Encoding(error)) => Err(error.into()),
        }
    }
}

impl<R> State<R> {
    const fn text(start: Start<R>, encoding: CharacterEncoding) -> Self {
        // The start has the limit, and tells whether more is there.
        Self::Text(Utf8Source::new(start, u64::MAX).with_encoding(encoding))
    }

    const fn start(&self) -> Option<&Start<R>> {
        match self {
            Self::Opening(start) | Self::Refused(start, _) => Some(start),
            Self::Text(text) => Some(text.get_ref()),
            Self::Changing => None,
        }
    }

    /// Goes on from [`Self::Opening`].
    fn settle(&mut self, encoding: Result<CharacterEncoding, EncodingError>) {
        let Self::Opening(start) = std::mem::replace(self, Self::Changing) else {
            return;
        };
        *self = match encoding {
            Ok(encoding) => Self::text(start, encoding),
            Err(error) => Self::Refused(start, error),
        };
    }
}
