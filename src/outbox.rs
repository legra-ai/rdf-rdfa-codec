//! Statements produced by one parser event, awaiting the caller's pull.

use std::collections::VecDeque;

use rdf_structural_model::Triple;

use crate::budget::RETAINED_ENTRIES;
use crate::expansion::Expansion;
use crate::statement::Statement;
use crate::weight::Weight;
use crate::{Config, Error};

/// The statements one parser event produced, handed out one at a time.
///
/// The reader fills it from exactly one parser event and drains it before it
/// reads another. One element contributes a statement per RDFa attribute
/// token, plus one `rdf:rest`/closing pair per live list it ends.
#[derive(Default)]
pub(crate) struct Outbox {
    // bounded: the statements of one event, capped by `limit`.
    statements: VecDeque<Statement>,
    /// The bytes of the statements since the outbox was last empty.
    held: usize,
    limit: usize,
    /// What the whole document has expanded to.
    pub(crate) expansion: Expansion,
    /// The event opened a script that holds JSON-LD.
    pub(crate) json_ld_script: bool,
}

impl Outbox {
    /// This emptied outbox, for a document read under `config`.
    pub(crate) fn within(self, config: &Config) -> Self {
        Self {
            limit: config.max_element_bytes.get(),
            ..self
        }
    }

    pub(crate) fn push(&mut self, statement: Statement) -> Result<(), Error> {
        let bytes = statement.weight() + size_of::<Triple>();
        self.expansion.charge(bytes)?;
        if self.statements.is_empty() {
            self.held = 0;
        } else if self.held.saturating_add(bytes) > self.limit {
            return Err(Error::ElementLimit { limit: self.limit });
        }
        self.held = self.held.saturating_add(bytes);
        self.statements.push_back(statement);
        Ok(())
    }

    /// The emptied outbox, for another document.
    pub(crate) fn emptied(mut self) -> Self {
        self.statements.clear();
        self.statements.shrink_to(RETAINED_ENTRIES);
        Self {
            statements: self.statements,
            ..Self::default()
        }
    }

    pub(crate) fn pop(&mut self) -> Option<Statement> {
        self.statements.pop_front()
    }
}
