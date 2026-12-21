//! Statements produced by one parser event, awaiting the caller's pull.

use std::collections::VecDeque;

use rdf_structural_model::Triple;

use crate::budget::RETAINED_ENTRIES;

/// The statements one XML event produced, handed out one at a time.
///
/// bounded: the reader fills it from exactly one parser event and drains it
/// before it reads another. One element contributes a statement per RDFa
/// attribute token, plus one `rdf:rest`/closing pair per live list it ends,
/// itself capped by the list limit.
#[derive(Default)]
pub(crate) struct Outbox(VecDeque<Triple>);

impl Outbox {
    pub(crate) fn push(&mut self, triple: Triple) {
        self.0.push_back(triple);
    }

    /// The emptied outbox, for another document.
    pub(crate) fn emptied(mut self) -> Self {
        self.0.clear();
        self.0.shrink_to(RETAINED_ENTRIES);
        self
    }

    pub(crate) fn pop(&mut self) -> Option<Triple> {
        self.0.pop_front()
    }
}
