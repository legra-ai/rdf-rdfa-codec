//! The token sink that drives the element stack from html5ever's tokenizer.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;

use html5ever::tokenizer::{TagKind, Token, TokenSink, TokenSinkResult};

use super::elements::OpenElements;
use super::event::HtmlEvent;
use super::names::ContentModel;

/// Receives tokens and queues element events for RDFa processing.
///
/// After each tag the tokenizer is suspended, so the queue holds the
/// events of at most one tag and the character data before it.
#[derive(Default)]
pub(crate) struct EventSink {
    elements: RefCell<OpenElements>,
    // bounded: the events of one tag and the text that precedes it.
    queue: RefCell<VecDeque<HtmlEvent>>,
    /// The tokenizer is running to the end of input and cannot suspend.
    ending: Cell<bool>,
}

impl EventSink {
    pub(crate) fn pop(&self) -> Option<HtmlEvent> {
        self.queue.borrow_mut().pop_front()
    }

    pub(crate) fn begin_ending(&self) {
        self.ending.set(true);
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
        let mut elements = self.elements.borrow_mut();
        let mut queue = self.queue.borrow_mut();
        match token {
            Token::TagToken(tag) => match tag.kind {
                TagKind::StartTag => match elements.start(tag, &mut queue) {
                    ContentModel::Markup => return self.suspend(),
                    ContentModel::Raw(kind) => return TokenSinkResult::RawData(kind),
                    ContentModel::Plaintext => return TokenSinkResult::Plaintext,
                },
                TagKind::EndTag => {
                    elements.end(&tag.name, &mut queue);
                    return self.suspend();
                }
            },
            Token::CharacterTokens(text) => elements.characters(text.to_string(), &mut queue),
            Token::CommentToken(text) => queue.push_back(HtmlEvent::Comment(text.to_string())),
            Token::DoctypeToken(_)
            | Token::NullCharacterToken
            | Token::EOFToken
            | Token::ParseError(_) => {}
        }
        TokenSinkResult::Continue
    }

    fn end(&self) {
        self.elements
            .borrow_mut()
            .finish(&mut self.queue.borrow_mut());
    }

    fn adjusted_current_node_present_but_not_in_html_namespace(&self) -> bool {
        self.elements.borrow().in_foreign_content()
    }
}
