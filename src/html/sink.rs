//! The token sink that drives the element stack from html5ever's tokenizer.

use std::cell::{Cell, RefCell};

use html5ever::tokenizer::{BufferQueue, TagKind, Token, TokenSink, TokenSinkResult};
use rdf_structural_model::DocumentPosition;

use super::elements::OpenElements;
use super::event::HtmlEvent;
use super::event_queue::EventQueue;
use super::input::{Place, TokenInput};
use super::names::ContentModel;

/// Receives tokens and queues element events for RDFa processing.
///
/// After each tag the tokenizer is suspended, so the queue holds the
/// events of at most one tag and the character data before it.
pub(crate) struct EventSink {
    elements: RefCell<OpenElements>,
    events: RefCell<EventQueue>,
    /// What the tokenizer reads.
    queue: BufferQueue,
    input: RefCell<TokenInput>,
    /// The tokenizer is running to the end of input and cannot suspend.
    ending: Cell<bool>,
    /// A tag has too many attributes; everything after it is ignored.
    exceeded: Cell<bool>,
}

impl EventSink {
    pub(crate) fn new(max_depth: usize) -> Self {
        Self {
            elements: RefCell::new(OpenElements::new(max_depth)),
            events: RefCell::default(),
            queue: BufferQueue::default(),
            input: RefCell::default(),
            ending: Cell::new(false),
            exceeded: Cell::new(false),
        }
    }

    pub(crate) fn pop(&self) -> Option<(HtmlEvent, Place)> {
        self.events.borrow_mut().pop_front()
    }

    /// Whether a tag after the queued events has too many attributes.
    pub(crate) const fn exceeded(&self) -> bool {
        self.exceeded.get()
    }

    /// Replace the consumed input by its next piece. `len` tells how many
    /// bytes of the document gave a part of the last one.
    pub(crate) fn next_piece(&self, piece: &str, len: impl Fn(&[u8]) -> u64) {
        self.leave_piece(len);
        if !self.exceeded.get() {
            self.input.borrow_mut().enter(piece, &self.queue);
        }
    }

    /// Give up the consumed piece of input.
    pub(crate) fn leave_piece(&self, len: impl Fn(&[u8]) -> u64) {
        if !self.input.borrow_mut().leave(len) {
            self.exceeded.set(true);
        }
    }

    /// Leave the last piece of the input.
    pub(crate) fn end_input(&self, len: impl Fn(&[u8]) -> u64) {
        self.ending.set(true);
        self.leave_piece(len);
    }

    /// Pass over bytes at the start of the document.
    pub(crate) fn skip(&self, bytes: u64) {
        self.input.borrow_mut().skip(bytes);
    }

    /// Where the token after the last complete one starts.
    pub(crate) fn start(&self) -> Place {
        self.input.borrow().start()
    }

    /// The bytes of the text in complete tokens.
    pub(crate) fn consumed(&self) -> u64 {
        self.input.borrow().consumed()
    }

    /// Where the current piece starts.
    pub(crate) fn front(&self) -> DocumentPosition {
        self.input.borrow().front()
    }

    pub(crate) fn position(&self, place: Place, len: impl Fn(&[u8]) -> u64) -> DocumentPosition {
        self.input.borrow_mut().position(place, len)
    }

    /// The input the tokenizer reads.
    pub(crate) const fn queue(&self) -> &BufferQueue {
        &self.queue
    }

    fn suspend(&self) -> TokenSinkResult<()> {
        if self.ending.get() {
            TokenSinkResult::Continue
        } else {
            TokenSinkResult::Script(())
        }
    }
}

impl TokenSink for EventSink {
    type Handle = ();

    fn process_token(&self, token: Token, _line: u64) -> TokenSinkResult<()> {
        if self.exceeded.get() || matches!(token, Token::ParseError(_)) {
            return TokenSinkResult::Continue;
        }
        let mut input = self.input.borrow_mut();
        let mut elements = self.elements.borrow_mut();
        let mut events = self.events.borrow_mut();
        let end = input.consumed_of(&self.queue);
        match token {
            Token::TagToken(tag) => {
                if input.has_too_many_attributes(end) {
                    self.exceeded.set(true);
                    return self.suspend();
                }
                events.token_at(input.markup(end));
                match tag.kind {
                    TagKind::StartTag => match elements.start(tag, &mut events) {
                        ContentModel::Markup => return self.suspend(),
                        ContentModel::Raw(kind) => return TokenSinkResult::RawData(kind),
                        ContentModel::Plaintext => return TokenSinkResult::Plaintext,
                    },
                    TagKind::EndTag => {
                        elements.end(&tag.name, &mut events);
                        return self.suspend();
                    }
                }
            }
            Token::CharacterTokens(text) => {
                events.token_at(input.characters(end));
                elements.characters(String::from(text), &mut events);
            }
            Token::CommentToken(text) => {
                events.token_at(input.markup(end));
                events.push_back(HtmlEvent::Comment(String::from(text)));
            }
            Token::DoctypeToken(_) => {
                input.markup(end);
            }
            Token::NullCharacterToken => {
                input.characters(end);
            }
            Token::EOFToken | Token::ParseError(_) => {}
        }
        TokenSinkResult::Continue
    }

    fn end(&self) {
        if self.exceeded.get() {
            return;
        }
        let mut events = self.events.borrow_mut();
        events.token_at(Place::InPiece(0));
        self.elements.borrow_mut().finish(&mut events);
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.elements.borrow().in_foreign_content()
    }
}
