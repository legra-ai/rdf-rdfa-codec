//! Element events with the place of their token.

use std::collections::VecDeque;

use super::event::HtmlEvent;
use super::input::Place;

/// The events of one token after another.
pub(super) struct EventQueue {
    // bounded: the events of one tag and of the text that precedes it in one
    // piece of input.
    events: VecDeque<(HtmlEvent, Place)>,
    /// Where the token starts whose events are pushed.
    place: Place,
}

impl Default for EventQueue {
    fn default() -> Self {
        Self {
            events: VecDeque::new(),
            place: Place::InPiece(0),
        }
    }
}

impl EventQueue {
    /// The next events are those of the token at `place`.
    pub(super) const fn token_at(&mut self, place: Place) {
        self.place = place;
    }

    pub(super) fn push_back(&mut self, event: HtmlEvent) {
        self.events.push_back((event, self.place));
    }

    pub(super) fn pop_front(&mut self) -> Option<(HtmlEvent, Place)> {
        self.events.pop_front()
    }
}
