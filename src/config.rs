//! Document bounds and identity shared by every host language.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;

/// The largest number of input bytes accepted for one document.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ByteLimit(NonZeroUsize);

impl ByteLimit {
    pub const fn new(bytes: NonZeroUsize) -> Self {
        Self(bytes)
    }

    pub const fn get(self) -> usize {
        self.0.get()
    }
}

/// Base IRI and resource bounds for one document.
#[derive(Clone, Debug)]
pub struct Config {
    pub(crate) base: Iri<String>,
    pub(crate) max_bytes: ByteLimit,
    pub(crate) max_depth: NonZeroUsize,
    pub(crate) max_list_entries: NonZeroUsize,
    pub(crate) blank_node_scope: Option<Iri<String>>,
    /// The document location, when a `<base>` element replaced it.
    pub(crate) location: Option<Iri<String>>,
}

impl Config {
    pub const fn new(base: Iri<String>, max_bytes: ByteLimit, max_depth: NonZeroUsize) -> Self {
        Self {
            base,
            max_bytes,
            max_depth,
            max_list_entries: NonZeroUsize::new(1024).unwrap(),
            blank_node_scope: None,
            location: None,
        }
    }

    /// Bound the number of list predicates across currently open scopes.
    #[must_use]
    pub fn with_list_limit(mut self, entries: NonZeroUsize) -> Self {
        self.max_list_entries = entries;
        self
    }

    /// Assign a distinct scope to each independently imported document.
    #[must_use]
    pub fn with_blank_node_scope(mut self, scope: Iri<String>) -> Self {
        self.blank_node_scope = Some(scope);
        self
    }

    /// The same bounds for a document with another base and input size.
    pub(crate) fn rebased(&self, base: Iri<String>, max_bytes: ByteLimit) -> Self {
        Self {
            location: Some(self.base.clone()),
            base,
            max_bytes,
            ..self.clone()
        }
    }
}
