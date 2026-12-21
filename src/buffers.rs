//! The allocations one reader hands to the next.

use crate::curie::InitialContext;
use crate::frame::Frame;
use crate::lists::ListScopes;
use crate::outbox::Outbox;

/// The buffers of a finished, failed or abandoned reader, for reading
/// another document of any host language with its `with_buffers`.
///
/// Reading many small documents this way builds the prefixes of the RDFa
/// initial context, which no document changes, once instead of once per
/// document, and allocates the working buffers once. No state of the
/// previous document remains: its base, prefixes, vocabulary, language,
/// lists, blank nodes, literals and patterns are dropped when the buffers
/// are taken.
///
/// The buffers hold no source. They retain at most the memory budget of the
/// reader they came from and about 130 KiB after a deeply nested document
/// with long literals; ordinary documents leave far less.
#[derive(Default)]
pub struct ReaderBuffers {
    /// The HTML input buffer, whose content is room. The XML readers have a
    /// buffered source of their own, which costs as much as reusing one.
    pub(crate) input: Vec<u8>,
    pub(crate) xml: XmlScratch,
    pub(crate) processor: ProcessorBuffers,
    pub(crate) out: Outbox,
}

/// The scratch of the XML readers.
#[derive(Default)]
pub(crate) struct XmlScratch {
    /// One XML event.
    pub(crate) event: Vec<u8>,
    /// The bytes of a document head that was read ahead.
    pub(crate) head: Vec<u8>,
}

/// The emptied state of a processor.
#[derive(Default)]
pub(crate) struct ProcessorBuffers {
    pub(crate) initial: Option<InitialContext>,
    pub(crate) frames: Vec<Frame>,
    pub(crate) lists: ListScopes,
    pub(crate) text: String,
    pub(crate) xml_fragment: String,
}

impl ReaderBuffers {
    /// Buffers that no reader has used yet. They hold no memory.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

impl std::fmt::Debug for ReaderBuffers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ReaderBuffers")
            .finish_non_exhaustive()
    }
}
