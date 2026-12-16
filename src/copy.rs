//! HTML+RDFa property copying through `rdfa:copy` and `rdfa:Pattern`.

use std::collections::{HashMap, HashSet};

use rdf_structural_model::{Subject, Term, Triple};

use crate::Error;

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const PATTERN: &str = "http://www.w3.org/ns/rdfa#Pattern";
const COPY: &str = "http://www.w3.org/ns/rdfa#copy";

/// The retained statements outgrew the pattern budget.
pub(crate) struct PatternOverflow {
    limit: usize,
}

impl PatternOverflow {
    pub(crate) fn into_error<E>(self) -> Error<E> {
        Error::PatternLimit { limit: self.limit }
    }
}

/// Retained bytes, charged against the document byte limit.
struct Budget {
    used: usize,
    limit: usize,
}

impl Budget {
    fn charge(&mut self, bytes: usize) -> Result<(), PatternOverflow> {
        self.used = self.used.saturating_add(bytes);
        if self.used > self.limit {
            return Err(PatternOverflow { limit: self.limit });
        }
        Ok(())
    }
}

/// First pass: which resources are patterns and which are copied.
pub(crate) struct PatternSurvey {
    patterns: HashSet<Subject>,
    copied: HashSet<Subject>,
    budget: Budget,
}

impl PatternSurvey {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            patterns: HashSet::new(),
            copied: HashSet::new(),
            budget: Budget { used: 0, limit },
        }
    }

    pub(crate) fn observe(&mut self, triple: &Triple) -> Result<(), PatternOverflow> {
        let predicate = triple.predicate().as_str();
        if predicate == RDF_TYPE && is_iri(triple.object(), PATTERN) {
            if self.patterns.insert(triple.subject().clone()) {
                self.budget.charge(subject_bytes(triple.subject()))?;
            }
        } else if predicate == COPY
            && let Some(target) = as_subject(triple.object())
            && self.copied.insert(target.clone())
        {
            self.budget.charge(subject_bytes(&target))?;
        }
        Ok(())
    }

    /// Patterns that some resource copies; only these are expanded and removed.
    pub(crate) fn into_expander(self) -> PatternExpander {
        let referenced = self
            .patterns
            .into_iter()
            .filter(|pattern| self.copied.contains(pattern))
            .collect();
        PatternExpander {
            referenced,
            statements: HashMap::new(),
            copies: Vec::new(),
            budget: Budget {
                used: 0,
                limit: self.budget.limit,
            },
        }
    }
}

/// Second pass: hold referenced patterns back and expand their copies.
pub(crate) struct PatternExpander {
    referenced: HashSet<Subject>,
    statements: HashMap<Subject, Vec<Triple>>,
    copies: Vec<(Subject, Subject)>,
    budget: Budget,
}

impl PatternExpander {
    pub(crate) fn is_empty(&self) -> bool {
        self.referenced.is_empty()
    }

    /// Return the statement to emit now, or `None` when it is retained.
    pub(crate) fn route(&mut self, triple: Triple) -> Result<Option<Triple>, PatternOverflow> {
        if self.referenced.contains(triple.subject()) {
            self.budget.charge(triple_bytes(&triple))?;
            self.statements
                .entry(triple.subject().clone())
                .or_default()
                .push(triple);
            return Ok(None);
        }
        if triple.predicate().as_str() == COPY
            && let Some(target) = as_subject(triple.object())
            && self.referenced.contains(&target)
        {
            self.budget.charge(triple_bytes(&triple))?;
            self.copies.push((triple.subject().clone(), target));
            return Ok(None);
        }
        Ok(Some(triple))
    }

    /// The copied statements for every resource that references a pattern.
    pub(crate) fn expansions(self) -> impl Iterator<Item = Triple> {
        let Self {
            statements, copies, ..
        } = self;
        copies.into_iter().flat_map(move |(target, pattern)| {
            // bounded: a copy of retained pattern statements, charged above.
            let mut emitted = Vec::new();
            let mut visited = HashSet::new();
            let mut queue = vec![pattern];
            while let Some(pattern) = queue.pop() {
                if !visited.insert(pattern.clone()) {
                    continue;
                }
                for triple in statements.get(&pattern).into_iter().flatten() {
                    let predicate = triple.predicate().as_str();
                    if predicate == RDF_TYPE && is_iri(triple.object(), PATTERN) {
                        continue;
                    }
                    if predicate == COPY
                        && let Some(next) = as_subject(triple.object())
                        && statements.contains_key(&next)
                    {
                        queue.push(next);
                        continue;
                    }
                    emitted.push(Triple::new(
                        target.clone(),
                        triple.predicate().clone(),
                        triple.object().clone(),
                    ));
                }
            }
            emitted
        })
    }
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
