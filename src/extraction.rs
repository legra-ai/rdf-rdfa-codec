//! The pull loop shared by every reader.

use rdf_structural_model::Triple;

use crate::Error;
use crate::copy::{DeferredCopies, PatternCopier};
use crate::outbox::Outbox;

/// A document read event by event into RDFa statements.
pub(crate) trait Events {
    /// Process one parser event into `out`. Returns false at the document end.
    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error>;
}

/// Where a document's extraction stands.
enum Stage {
    /// Reading parser events.
    Events,
    /// Draining the statements of the final parser event.
    Ending,
    /// Releasing the statements held back for `rdfa:copy`.
    Deferred(Box<DeferredCopies>),
    /// The document has ended or failed.
    Done,
}

/// Turns parser events into statements, one per pull.
pub(crate) struct Extraction<E> {
    events: E,
    out: Outbox,
    copier: Option<PatternCopier>,
    stage: Stage,
}

impl<E: Events> Extraction<E> {
    /// Extraction through the emptied `out`. With a `copier` it expands `rdfa:copy` links to `rdfa:Pattern` resources.
    pub(crate) fn new(events: E, copier: Option<PatternCopier>, out: Outbox) -> Self {
        Self {
            events,
            out,
            copier,
            stage: Stage::Events,
        }
    }

    /// The document's events and the emptied outbox.
    pub(crate) fn into_parts(self) -> (E, Outbox) {
        (self.events, self.out.emptied())
    }

    /// The next statement, or `None` once the document has ended.
    pub(crate) async fn next(&mut self) -> Result<Option<Triple>, Error> {
        let result = self.advance().await;
        if result.is_err() {
            self.stage = Stage::Done;
        }
        result
    }

    async fn advance(&mut self) -> Result<Option<Triple>, Error> {
        loop {
            match &mut self.stage {
                Stage::Events => {
                    if let Some(triple) = self.routed()? {
                        return Ok(Some(triple));
                    }
                    if !self.events.step(&mut self.out).await? {
                        self.stage = Stage::Ending;
                    }
                }
                Stage::Ending => {
                    if let Some(triple) = self.routed()? {
                        return Ok(Some(triple));
                    }
                    self.stage = match self.copier.take() {
                        Some(copier) => Stage::Deferred(Box::new(copier.finish())),
                        None => Stage::Done,
                    };
                }
                Stage::Deferred(deferred) => {
                    let next = deferred.next();
                    if next.is_none() {
                        self.stage = Stage::Done;
                    }
                    return Ok(next);
                }
                Stage::Done => return Ok(None),
            }
        }
    }

    /// The next produced statement that is not held back for copying.
    fn routed(&mut self) -> Result<Option<Triple>, Error> {
        while let Some(triple) = self.out.pop() {
            let triple = match &mut self.copier {
                Some(copier) => copier.route(triple)?,
                None => Some(triple),
            };
            if triple.is_some() {
                return Ok(triple);
            }
        }
        Ok(None)
    }
}
