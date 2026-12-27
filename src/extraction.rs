//! The pull loop shared by every reader.

use iri_namespace::PrefixLabel;
use iri_rfc3987::IriRef;
use rdf_structural_model::{DatatypeOrigin, DocumentPosition, Triple};
use xml_input::CharacterEncoding;

use crate::copy::{DeferredCopies, PatternCopier};
use crate::declared::DeclaredPrefixes;
use crate::json_ld_scripts::JsonLdScripts;
use crate::outbox::Outbox;
use crate::statement::Statement;
use crate::{Config, Error};

/// A document read event by event into RDFa statements.
pub(crate) trait Events {
    /// Whether dropping a pending [`Self::step`] loses no input.
    const RESUMES: bool;

    /// Process one parser event into `out`. Returns false at the document end.
    async fn step(&mut self, out: &mut Outbox) -> Result<bool, Error>;

    /// The prefixes that the document declared so far, if they are kept.
    fn declared(&self) -> Option<&DeclaredPrefixes>;

    /// The encoding in which the document is read, once that is known.
    fn encoding(&self) -> Option<CharacterEncoding>;

    /// The name of the encoding in the document, as far as it was read.
    fn declared_encoding(&self) -> Option<&str>;

    /// Where the event of the last step starts.
    fn position(&self) -> DocumentPosition;
}

/// Where a document's extraction stands.
enum Stage {
    /// Reading parser events.
    Events,
    /// Draining the statements of the final parser event.
    Ending,
    /// Releasing the statements held back for `rdfa:copy`.
    Deferred(Box<DeferredCopies>),
    /// The document has ended.
    Done,
    /// Reading failed.
    Failed,
}

/// Turns parser events into statements, one per pull.
pub(crate) struct Extraction<E> {
    events: E,
    out: Outbox,
    copier: Option<PatternCopier>,
    stage: Stage,
    /// Where reading failed on the document itself.
    failed_at: Option<DocumentPosition>,
    /// How the literal of the last statement got its datatype.
    datatype: Option<DatatypeOrigin>,
    /// The JSON-LD scripts opened so far.
    scripts: JsonLdScripts,
    /// Set while a step awaits input; still set on entry only when the
    /// future of an earlier pull was dropped before it completed.
    reading: bool,
}

impl<E: Events> Extraction<E> {
    /// Extraction through the emptied `out`. With a `copier` it expands `rdfa:copy` links to `rdfa:Pattern` resources.
    pub(crate) fn new(
        events: E,
        copier: Option<PatternCopier>,
        out: Outbox,
        config: &Config,
    ) -> Self {
        Self {
            events,
            out: out.within(config),
            copier,
            stage: Stage::Events,
            failed_at: None,
            datatype: None,
            scripts: JsonLdScripts::default(),
            reading: false,
        }
    }

    /// The document's events and the emptied outbox.
    pub(crate) fn into_parts(self) -> (E, Outbox) {
        (self.events, self.out.emptied())
    }

    /// The prefixes that the document declared so far.
    pub(crate) fn declared_prefixes(
        &self,
    ) -> impl Iterator<Item = (&PrefixLabel<String>, &IriRef<String>)> {
        self.events
            .declared()
            .into_iter()
            .flat_map(DeclaredPrefixes::iter)
    }

    /// The encoding in which the document is read.
    pub(crate) fn encoding(&self) -> Option<CharacterEncoding> {
        self.events.encoding()
    }

    /// The name of the encoding in the document.
    pub(crate) fn declared_encoding(&self) -> Option<&str> {
        self.events.declared_encoding()
    }

    /// Where the document could not be read further.
    pub(crate) const fn error_position(&self) -> Option<DocumentPosition> {
        self.failed_at
    }

    /// The JSON-LD scripts opened so far.
    pub(crate) const fn json_ld_scripts(&self) -> JsonLdScripts {
        self.scripts
    }

    /// How the literal of the last statement got its datatype.
    pub(crate) const fn datatype_origin(&self) -> Option<DatatypeOrigin> {
        self.datatype
    }

    /// The next statement, or `None` once the document has ended.
    pub(crate) async fn next(&mut self) -> Result<Option<Triple>, Error> {
        if std::mem::take(&mut self.reading) && !E::RESUMES {
            self.stage = Stage::Failed;
            return Err(Error::Interrupted);
        }
        self.datatype = None;
        let result = self.advance().await;
        if let Err(error) = &result {
            self.stage = Stage::Failed;
            if error.is_in_document() {
                self.failed_at = Some(if error.is_at_start() {
                    DocumentPosition::START
                } else {
                    self.events.position()
                });
            }
        }
        Ok(result?.map(|statement| {
            self.datatype = statement.datatype;
            statement.triple
        }))
    }

    async fn advance(&mut self) -> Result<Option<Statement>, Error> {
        loop {
            match &mut self.stage {
                Stage::Events => {
                    if let Some(triple) = self.routed()? {
                        return Ok(Some(triple));
                    }
                    self.reading = true;
                    let more = self.events.step(&mut self.out).await;
                    self.reading = false;
                    if std::mem::take(&mut self.out.json_ld_script) {
                        self.scripts.add(|| self.events.position());
                    }
                    if !more? {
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
                    let next = deferred.next(&mut self.out.expansion)?;
                    if next.is_none() {
                        self.stage = Stage::Done;
                    }
                    return Ok(next);
                }
                Stage::Done => return Ok(None),
                Stage::Failed => return Err(Error::Failed),
            }
        }
    }

    /// The next produced statement that is not held back for copying.
    fn routed(&mut self) -> Result<Option<Statement>, Error> {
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
