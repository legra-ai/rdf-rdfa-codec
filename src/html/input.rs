//! The tokenizer's input, and where its tokens start in the document.

use html5ever::tendril::StrTendril;
use html5ever::tokenizer::BufferQueue;
use rdf_structural_model::DocumentPosition;

use super::attribute_count::{AttributeCount, UNCOUNTED_BYTES};

/// A place in the document, resolved to a line only when it is needed.
#[derive(Clone, Copy)]
pub(super) enum Place {
    /// At this byte of the current piece.
    InPiece(usize),
    /// In an earlier piece.
    Earlier(DocumentPosition),
}

/// One piece of decoded input.
pub(super) enum Piece<'a> {
    Text(&'a str),
    /// This many bytes that are not UTF-8, decoded as U+FFFD.
    Replaced(usize),
}

/// The current piece of input, which the tokenizer has consumed up to the
/// end of its last token and, usually, not beyond.
pub(super) struct TokenInput {
    piece: StrTendril,
    /// The bytes the piece has in the document.
    length: usize,
    /// The last byte before the piece.
    previous: u8,
    /// Where the piece starts.
    front: DocumentPosition,
    /// The place up to which lines in the piece were counted.
    counted: (usize, DocumentPosition),
    /// Where the next token starts.
    start: Place,
    /// Where the current run of character data starts.
    run: Option<Place>,
    /// The last token ended with a CR at the end of its piece. A LF that
    /// follows belongs to it.
    after_return: bool,
    /// The attributes of a tag that began in an earlier piece.
    attributes: Option<AttributeCount>,
}

impl Default for TokenInput {
    fn default() -> Self {
        Self {
            piece: StrTendril::new(),
            length: 0,
            previous: 0,
            front: DocumentPosition::START,
            counted: (0, DocumentPosition::START),
            start: Place::InPiece(0),
            run: None,
            after_return: false,
            attributes: None,
        }
    }
}

impl TokenInput {
    /// Where the token after the last complete one starts.
    pub(super) const fn start(&self) -> Place {
        self.start
    }

    /// The bytes of the document before [`Self::start`].
    pub(super) const fn consumed(&self) -> u64 {
        match self.start {
            Place::InPiece(at) => self.front.byte_offset() + at as u64,
            Place::Earlier(position) => position.byte_offset(),
        }
    }

    /// Pass over bytes before the first piece, without a line feed.
    pub(super) const fn skip(&mut self, bytes: usize) {
        let offset = self.front.byte_offset() + bytes as u64;
        self.front = DocumentPosition::new(offset, self.front.line());
        self.counted = (0, self.front);
    }

    /// The position of `place`, which counts the lines before it.
    pub(super) fn position(&mut self, place: Place) -> DocumentPosition {
        let at = match place {
            Place::Earlier(position) => return position,
            Place::InPiece(at) => at,
        };
        if self.length != self.piece.len() {
            let offset = self.front.byte_offset() + at.min(self.length) as u64;
            return DocumentPosition::new(offset, self.front.line());
        }
        let bytes = self.piece.as_bytes();
        let (counted, position) = self.counted;
        if at < counted {
            return self.front.after(&bytes[..at]);
        }
        self.counted = (at, position.after(&bytes[counted..at]));
        self.counted.1
    }

    /// Leave the current piece, which the tokenizer has consumed. Returns
    /// false when its unfinished tag has too many attributes.
    #[must_use]
    pub(super) fn leave(&mut self) -> bool {
        let unfinished = match self.start {
            Place::InPiece(at) => {
                self.attributes = None;
                self.piece.as_bytes().get(at..).unwrap_or_default()
            }
            Place::Earlier(_) => self.piece.as_bytes(),
        };
        if !unfinished.is_empty() {
            self.attributes
                .get_or_insert_with(AttributeCount::new)
                .read(unfinished);
        }
        self.run = self.run.map(|run| Place::Earlier(self.position(run)));
        self.start = match self.start {
            Place::InPiece(at) if at >= self.piece.len() => Place::InPiece(0),
            start => Place::Earlier(self.position(start)),
        };
        self.front = self.position(Place::InPiece(self.piece.len()));
        self.counted = (0, self.front);
        self.previous = self
            .piece
            .as_bytes()
            .last()
            .copied()
            .unwrap_or(self.previous);
        self.piece = StrTendril::new();
        self.length = 0;
        self.attributes
            .as_ref()
            .is_none_or(|attributes| !attributes.exceeds_limit())
    }

    /// Add the next piece to the tokenizer's `queue`, after [`Self::leave`].
    pub(super) fn enter(&mut self, piece: &Piece<'_>, queue: &BufferQueue) {
        (self.piece, self.length) = match piece {
            Piece::Text(text) => (StrTendril::from_slice(text), text.len()),
            Piece::Replaced(bytes) => (StrTendril::from_char(char::REPLACEMENT_CHARACTER), *bytes),
        };
        if std::mem::take(&mut self.after_return) && self.piece.starts_with('\n') {
            self.start = Place::InPiece(1);
        }
        queue.push_back(self.piece.clone());
    }

    /// Record a token of character data that ends before `end` in the piece.
    /// Returns where its run starts.
    pub(super) fn characters(&mut self, end: usize) -> Place {
        let run = *self.run.get_or_insert(self.start);
        let last = end
            .checked_sub(1)
            .map_or(self.previous, |last| self.piece.as_bytes()[last]);
        self.after_return = false;
        self.start = Place::InPiece(match last {
            // The tokenizer reads one character further to tell that a `<`
            // is text. That character can be the `<` of the next tag.
            b'<' if end > 0 => end - 1,
            b'\r' => match self.piece.as_bytes().get(end) {
                Some(b'\n') => end + 1,
                Some(_) => end,
                None => {
                    self.after_return = true;
                    end
                }
            },
            _ => end,
        });
        run
    }

    /// Record a tag, comment or DOCTYPE that ends before `end` in the piece.
    /// Returns where it starts.
    pub(super) fn markup(&mut self, end: usize) -> Place {
        self.run = None;
        self.after_return = false;
        std::mem::replace(&mut self.start, Place::InPiece(end))
    }

    /// Whether the tag that ends before `end` has too many attributes, which
    /// is to be asked before [`Self::markup`].
    pub(super) fn has_too_many_attributes(&mut self, end: usize) -> bool {
        let (begin, mut attributes) = match self.start {
            Place::InPiece(at) if end.saturating_sub(at) <= UNCOUNTED_BYTES => return false,
            Place::InPiece(at) => (at, AttributeCount::new()),
            Place::Earlier(_) => match self.attributes.take() {
                Some(attributes) => (0, attributes),
                None => return false,
            },
        };
        attributes.read(&self.piece.as_bytes()[begin..end]);
        attributes.exceeds_limit()
    }

    /// The bytes of the piece that are no longer in `queue`.
    pub(super) fn consumed_of(&self, queue: &BufferQueue) -> usize {
        let Some(front) = queue.pop_front() else {
            return self.piece.len();
        };
        let mut left = front.len();
        if !queue.is_empty() {
            // bounded: the piece and what the tokenizer put back.
            let mut rest = Vec::new();
            while let Some(buffer) = queue.pop_front() {
                left += buffer.len();
                rest.push(buffer);
            }
            for buffer in rest {
                queue.push_back(buffer);
            }
        }
        queue.push_front(front);
        // The tokenizer can put back characters of an earlier piece.
        self.piece.len().saturating_sub(left)
    }
}
