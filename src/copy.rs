//! HTML+RDFa property copying through `rdfa:copy` and `rdfa:Pattern`.
//!
//! The copier runs in the same single pass as extraction. A resource is a
//! pattern from the statement that types it `rdfa:Pattern` onwards; its
//! statements from there on, and every `rdfa:copy` link, are held back
//! until the document ends, when copies are expanded and unreferenced
//! patterns and their statements are released. Every other statement passes
//! through at once.

use std::collections::{HashMap, HashSet};
use std::vec;

use rdf_structural_model::{Subject, Term, Triple};

use crate::Error;
use crate::expansion::Expansion;
use crate::statement::Statement;
use crate::weight::Weight;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const PATTERN: &str = "http://www.w3.org/ns/rdfa#Pattern";
const COPY: &str = "http://www.w3.org/ns/rdfa#copy";

/// Retained bytes, charged against the document byte limit.
struct Budget {
    used: usize,
    limit: usize,
}

impl Budget {
    fn charge(&mut self, bytes: usize) -> Result<(), Error> {
        self.used = self.used.saturating_add(bytes);
        if self.used > self.limit {
            return Err(Error::PatternLimit { limit: self.limit });
        }
        Ok(())
    }
}

/// Holds back pattern statements and `rdfa:copy` links during extraction.
///
/// bounded: the held statements are charged against the pattern budget.
pub(crate) struct PatternCopier {
    patterns: HashMap<Subject, Vec<Statement>>,
    order: Vec<Subject>,
    links: Vec<Statement>,
    budget: Budget,
}

impl PatternCopier {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            patterns: HashMap::new(),
            order: Vec::new(),
            links: Vec::new(),
            budget: Budget { used: 0, limit },
        }
    }

    /// Return the statement to emit now, or `None` when it is held back.
    pub(crate) fn route(&mut self, statement: Statement) -> Result<Option<Statement>, Error> {
        let triple = &statement.triple;
        let declares_pattern =
            triple.predicate().as_str() == RDF_TYPE && is_iri(triple.object(), PATTERN);
        if declares_pattern && !self.patterns.contains_key(triple.subject()) {
            self.budget.charge(triple.subject().weight())?;
            self.order.push(triple.subject().clone());
            self.patterns.insert(triple.subject().clone(), Vec::new());
        }
        if let Some(statements) = self.patterns.get_mut(triple.subject()) {
            self.budget.charge(triple.weight())?;
            statements.push(statement);
            return Ok(None);
        }
        if copy_target(triple).is_some() {
            self.budget.charge(triple.weight())?;
            self.links.push(statement);
            return Ok(None);
        }
        Ok(Some(statement))
    }

    /// The held statements, released once the document has ended.
    pub(crate) fn finish(mut self) -> DeferredCopies {
        let mut links = Vec::new();
        for link in std::mem::take(&mut self.links) {
            match self.patterns.get_mut(link.triple.subject()) {
                Some(statements) => statements.push(link),
                None => links.push(link),
            }
        }
        let referenced: HashSet<Subject> = links
            .iter()
            .chain(self.patterns.values().flatten())
            .filter_map(|statement| copy_target(&statement.triple))
            .filter(|target| self.patterns.contains_key(target))
            .collect();
        let unreferenced: Vec<Subject> = self
            .order
            .into_iter()
            .filter(|pattern| !referenced.contains(pattern))
            .collect();
        DeferredCopies {
            patterns: self.patterns,
            referenced,
            links: links.into_iter(),
            copying: None,
            unreferenced: unreferenced.into_iter(),
            released: Vec::new().into_iter(),
        }
    }
}

/// Unreferenced patterns, then copies, released one statement at a time.
pub(crate) struct DeferredCopies {
    patterns: HashMap<Subject, Vec<Statement>>,
    referenced: HashSet<Subject>,
    links: vec::IntoIter<Statement>,
    copying: Option<Copying>,
    unreferenced: vec::IntoIter<Subject>,
    released: vec::IntoIter<Statement>,
}

impl DeferredCopies {
    /// The next statement, whose bytes count towards `made`.
    pub(crate) fn next(&mut self, made: &mut Expansion) -> Result<Option<Statement>, Error> {
        loop {
            if let Some(copying) = &mut self.copying {
                if let Some(triple) = copying.next(&self.patterns, &self.referenced, made)? {
                    return Ok(Some(triple));
                }
                self.copying = None;
            }
            if let Some(triple) = self.released.next() {
                return Ok(Some(triple));
            }
            if let Some(pattern) = self.unreferenced.next() {
                self.released = self
                    .patterns
                    .remove(&pattern)
                    .unwrap_or_default()
                    .into_iter();
                continue;
            }
            let Some(link) = self.links.next() else {
                return Ok(None);
            };
            match copy_target(&link.triple).filter(|target| self.referenced.contains(target)) {
                Some(pattern) => {
                    self.copying = Some(Copying::new(link.triple.subject().clone(), pattern));
                }
                None => return Ok(Some(link)),
            }
        }
    }
}

/// The statements one resource copies from a pattern and its own copies.
struct Copying {
    target: Subject,
    // bounded: patterns reachable from one copy link, all held above.
    queue: Vec<Subject>,
    visited: HashSet<Subject>,
    current: Option<(Subject, usize)>,
}

impl Copying {
    fn new(target: Subject, pattern: Subject) -> Self {
        Self {
            target,
            queue: vec![pattern],
            visited: HashSet::new(),
            current: None,
        }
    }

    fn next(
        &mut self,
        patterns: &HashMap<Subject, Vec<Statement>>,
        referenced: &HashSet<Subject>,
        made: &mut Expansion,
    ) -> Result<Option<Statement>, Error> {
        loop {
            let Some((pattern, index)) = &mut self.current else {
                let Some(pattern) = self.queue.pop() else {
                    return Ok(None);
                };
                made.charge(pattern.weight() + size_of::<Triple>())?;
                if self.visited.insert(pattern.clone()) {
                    self.current = Some((pattern, 0));
                }
                continue;
            };
            let Some(statement) = patterns.get(pattern).and_then(|all| all.get(*index)) else {
                self.current = None;
                continue;
            };
            let triple = &statement.triple;
            *index += 1;
            made.charge(self.target.weight() + triple.weight() + size_of::<Triple>())?;
            let predicate = triple.predicate().as_str();
            if predicate == RDF_TYPE && is_iri(triple.object(), PATTERN) {
                continue;
            }
            if let Some(next) = copy_target(triple).filter(|next| referenced.contains(next)) {
                self.queue.push(next);
                continue;
            }
            return Ok(Some(statement.copied_to(self.target.clone())));
        }
    }
}

/// The resource an `rdfa:copy` statement points at.
fn copy_target(triple: &Triple) -> Option<Subject> {
    if triple.predicate().as_str() != COPY {
        return None;
    }
    as_subject(triple.object())
}

fn is_iri(term: &Term, iri: &str) -> bool {
    matches!(term, Term::Iri(value) if value.as_str() == iri)
}

fn as_subject(term: &Term) -> Option<Subject> {
    match term {
        Term::Iri(iri) => Some(Subject::Iri(iri.clone())),
        Term::BlankNode(blank) => Some(Subject::BlankNode(blank.clone())),
        _ => None,
    }
}
