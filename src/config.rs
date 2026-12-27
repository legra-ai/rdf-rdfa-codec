//! Document bounds and identity shared by every host language.

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use memory_budget::reader::{MemoryBudget, MemoryBudgetError};
use xml_input::CharacterEncoding;

use crate::base::Base;
use crate::budget::MemoryPlan;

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
    pub(crate) base: Base,
    pub(crate) max_bytes: ByteLimit,
    pub(crate) max_depth: NonZeroUsize,
    pub(crate) max_list_entries: NonZeroUsize,
    pub(crate) max_prefixes: NonZeroUsize,
    pub(crate) max_element_bytes: NonZeroUsize,
    pub(crate) declared_prefix_bytes: Option<NonZeroUsize>,
    pub(crate) blank_node_scope: Option<Iri<String>>,
    /// The document location, when a `<base>` element replaced it.
    pub(crate) location: Option<Base>,
    pub(crate) memory: MemoryPlan,
    pub(crate) encoding: Option<CharacterEncoding>,
}

impl Config {
    /// Read a document whose location is `base`.
    pub const fn new(base: Iri<String>, max_bytes: ByteLimit, max_depth: NonZeroUsize) -> Self {
        Self::with_base(Base::Known(base), max_bytes, max_depth)
    }

    /// Read a document whose location is not known. The document can still
    /// set an absolute base with `xml:base`, or with `<base>` in HTML.
    ///
    /// Without one, a statement that needs the IRI of a relative reference,
    /// or of the document itself, is refused with
    /// [`Error::RelativeIri`](crate::Error::RelativeIri). An RDFa `vocab`
    /// gives a statement about the document, so it needs a base too. Relative
    /// links that no statement uses do not matter.
    pub const fn without_base(max_bytes: ByteLimit, max_depth: NonZeroUsize) -> Self {
        Self::with_base(Base::Unknown, max_bytes, max_depth)
    }

    const fn with_base(base: Base, max_bytes: ByteLimit, max_depth: NonZeroUsize) -> Self {
        Self {
            base,
            max_bytes,
            max_depth,
            max_list_entries: NonZeroUsize::new(1024).unwrap(),
            max_prefixes: NonZeroUsize::new(256).unwrap(),
            max_element_bytes: NonZeroUsize::new(16 * 1024 * 1024).unwrap(),
            declared_prefix_bytes: None,
            blank_node_scope: None,
            location: None,
            memory: MemoryPlan::DEFAULT_PLAN,
            encoding: None,
        }
    }

    /// The smallest memory budget: a 512-byte input buffer.
    pub const MINIMUM_MEMORY_BUDGET: MemoryBudget = MemoryPlan::MINIMUM;

    /// The default memory budget: an 8 KiB input buffer.
    pub const DEFAULT_MEMORY_BUDGET: MemoryBudget = MemoryPlan::DEFAULT;

    /// Set the size of the reader's input buffer. The XML and XHTML readers
    /// allocate it at once; the HTML reader starts at 8 KiB at most and
    /// doubles while reads fill it. The budget changes speed and memory,
    /// never which statements are read or when one is returned.
    ///
    /// It is *not* a cap on the reader's whole heap. What a document forces
    /// the reader to hold comes on top, under the other limits; the README
    /// lists every part.
    ///
    /// # Errors
    ///
    /// A budget below [`Config::MINIMUM_MEMORY_BUDGET`].
    pub fn with_memory_budget(mut self, budget: MemoryBudget) -> Result<Self, MemoryBudgetError> {
        self.memory = MemoryPlan::try_new(budget)?;
        Ok(self)
    }

    /// Read the document in `encoding`, which the caller knows from outside
    /// it, such as from the `charset` of an HTTP `Content-Type`. Only a byte
    /// order mark outranks it (RFC 7303, section 3); the encoding that the
    /// XML declaration names is not looked at.
    ///
    /// Text that was decoded before it came here is in
    /// [`CharacterEncoding::UTF_8`], whatever its declaration says.
    ///
    /// This is for the XML and XHTML readers. [`HtmlReader`] reads UTF-8 only,
    /// and refuses a document that is said to be in another encoding with
    /// [`Error::Unsupported`].
    ///
    /// [`HtmlReader`]: crate::HtmlReader
    /// [`Error::Unsupported`]: crate::Error::Unsupported
    #[must_use]
    pub const fn with_encoding(mut self, encoding: CharacterEncoding) -> Self {
        self.encoding = Some(encoding);
        self
    }

    /// Bound the number of list predicates across currently open scopes.
    #[must_use]
    pub fn with_list_limit(mut self, entries: NonZeroUsize) -> Self {
        self.max_list_entries = entries;
        self
    }

    /// Bound the number of prefix declarations in scope of one element
    /// (default: 256).
    #[must_use]
    pub fn with_prefix_limit(mut self, declarations: NonZeroUsize) -> Self {
        self.max_prefixes = declarations;
        self
    }

    /// Keep the prefixes that the document declares, in at most `bytes`, for
    /// the `declared_prefixes` method of the readers, such as
    /// [`HtmlReader::declared_prefixes`]. A document that declares more is
    /// refused with [`Error::DeclaredPrefixLimit`]. By default none are kept.
    ///
    /// [`HtmlReader::declared_prefixes`]: crate::HtmlReader::declared_prefixes
    /// [`Error::DeclaredPrefixLimit`]: crate::Error::DeclaredPrefixLimit
    #[must_use]
    pub fn with_declared_prefixes(mut self, bytes: NonZeroUsize) -> Self {
        self.declared_prefix_bytes = Some(bytes);
        self
    }

    /// Bound the bytes of the statements that one tag gives (default:
    /// 16 MiB), which wait until the caller pulls them. Each of its many
    /// predicates can repeat a long subject and value. A single statement
    /// is always given.
    #[must_use]
    pub fn with_element_limit(mut self, bytes: NonZeroUsize) -> Self {
        self.max_element_bytes = bytes;
        self
    }

    /// Assign a distinct scope to each independently imported document.
    #[must_use]
    pub fn with_blank_node_scope(mut self, scope: Iri<String>) -> Self {
        self.blank_node_scope = Some(scope);
        self
    }

    /// The same bounds for a document with another base and input size.
    pub(crate) fn rebased(&self, base: Base, max_bytes: ByteLimit) -> Self {
        Self {
            location: Some(self.base.clone()),
            base,
            max_bytes,
            ..self.clone()
        }
    }
}
