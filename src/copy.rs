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
    patterns: HashMap<Subject, Vec<Triple>>,
    order: Vec<Subject>,
    links: Vec<Triple>,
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
    pub(crate) fn route(&mut self, triple: Triple) -> Result<Option<Triple>, Error> {
        let declares_pattern =
            triple.predicate().as_str() == RDF_TYPE && is_iri(triple.object(), PATTERN);
        if declares_pattern && !self.patterns.contains_key(triple.subject()) {
            self.budget.charge(subject_bytes(triple.subject()))?;
            self.order.push(triple.subject().clone());
            self.patterns.insert(triple.subject().clone(), Vec::new());
        }
        if let Some(statements) = self.patterns.get_mut(triple.subject()) {
            self.budget.charge(triple_bytes(&triple))?;
            statements.push(triple);
            return Ok(None);
        }
        if copy_target(&triple).is_some() {
            self.budget.charge(triple_bytes(&triple))?;
            self.links.push(triple);
            return Ok(None);
        }
        Ok(Some(triple))
    }

    /// The held statements, released once the document has ended.
    pub(crate) fn finish(mut self) -> DeferredCopies {
        let mut links = Vec::new();
        for link in std::mem::take(&mut self.links) {
            match self.patterns.get_mut(link.subject()) {
                Some(statements) => statements.push(link),
                None => links.push(link),
            }
        }
        let referenced: HashSet<Subject> = links
            .iter()
            .chain(self.patterns.values().flatten())
            .filter_map(copy_target)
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
            expansion: None,
            unreferenced: unreferenced.into_iter(),
            released: Vec::new().into_iter(),
        }
    }
}

/// Unreferenced patterns, then copies, released one statement at a time.
pub(crate) struct DeferredCopies {
    patterns: HashMap<Subject, Vec<Triple>>,
    referenced: HashSet<Subject>,
    links: vec::IntoIter<Triple>,
    expansion: Option<Expansion>,
    unreferenced: vec::IntoIter<Subject>,
    released: vec::IntoIter<Triple>,
}

impl DeferredCopies {
    pub(crate) fn next(&mut self) -> Option<Triple> {
        loop {
            if let Some(expansion) = &mut self.expansion {
                if let Some(triple) = expansion.next(&self.patterns, &self.referenced) {
                    return Some(triple);
                }
                self.expansion = None;
            }
            if let Some(triple) = self.released.next() {
                return Some(triple);
            }
            if let Some(pattern) = self.unreferenced.next() {
                self.released = self
                    .patterns
                    .remove(&pattern)
                    .unwrap_or_default()
                    .into_iter();
                continue;
            }
            let link = self.links.next()?;
            match copy_target(&link).filter(|target| self.referenced.contains(target)) {
                Some(pattern) => {
                    self.expansion = Some(Expansion::new(link.subject().clone(), pattern));
                }
                None => return Some(link),
            }
        }
    }
}

/// The statements one resource copies from a pattern and its own copies.
struct Expansion {
    target: Subject,
    // bounded: patterns reachable from one copy link, all held above.
    queue: Vec<Subject>,
    visited: HashSet<Subject>,
    current: Option<(Subject, usize)>,
}

impl Expansion {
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
        patterns: &HashMap<Subject, Vec<Triple>>,
        referenced: &HashSet<Subject>,
    ) -> Option<Triple> {
        loop {
            let Some((pattern, index)) = &mut self.current else {
                let pattern = self.queue.pop()?;
                if self.visited.insert(pattern.clone()) {
                    self.current = Some((pattern, 0));
                }
                continue;
            };
            let Some(triple) = patterns.get(pattern).and_then(|all| all.get(*index)) else {
                self.current = None;
                continue;
            };
            *index += 1;
            let predicate = triple.predicate().as_str();
            if predicate == RDF_TYPE && is_iri(triple.object(), PATTERN) {
                continue;
            }
            if let Some(next) = copy_target(triple).filter(|next| referenced.contains(next)) {
                self.queue.push(next);
                continue;
            }
            return Some(Triple::new(
                self.target.clone(),
                triple.predicate().clone(),
                triple.object().clone(),
            ));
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

fn subject_bytes(subject: &Subject) -> usize {
    match subject {
        Subject::Iri(iri) => iri.as_str().len(),
        Subject::BlankNode(blank) => blank.label().len() + blank.scope().as_str().len(),
        Subject::Extension(never) => match *never {},
    }
}

fn triple_bytes(triple: &Triple) -> usize {
    let object = match triple.object() {
        Term::Iri(iri) => iri.as_str().len(),
        Term::BlankNode(blank) => blank.label().len() + blank.scope().as_str().len(),
        Term::Literal(literal) => literal.lexical().len() + 64,
        _ => 64,
    };
    subject_bytes(triple.subject()) + triple.predicate().as_str().len() + object
}
