//! The public HTML+RDFa reader.

use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

use super::events::HtmlEvents;
use crate::copy::PatternCopier;
use crate::extraction::Extraction;
use crate::{Config, Error, ReaderBuffers};

/// Pulls statements from one HTML+RDFa 1.1 document.
///
/// The document is tokenized incrementally and RDFa statements are emitted
/// as soon as each element's context is known. The source is read on
/// demand, at most one input buffer ahead, only while the caller awaits
/// [`HtmlReader::next`]. Events before the body are held until the base IRI
/// is settled. `rdfa:copy` statements and pattern statements are held back
/// until the document ends. An error ends the document.
pub struct HtmlReader<R> {
    extraction: Extraction<HtmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> HtmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        Self::with_buffers(source, config, ReaderBuffers::new())
    }

    /// As [`HtmlReader::new`], in the buffers of an earlier reader.
    pub fn with_buffers(source: R, config: &Config, mut buffers: ReaderBuffers) -> Self {
        let copier = PatternCopier::new(config.max_bytes.get());
        let out = std::mem::take(&mut buffers.out);
        let events = HtmlEvents::new(source, config.clone(), buffers);
        Self {
            extraction: Extraction::new(events, Some(copier), out),
        }
    }

    /// The reader's buffers, for reading another document. The reader may
    /// have finished, failed, or stopped anywhere; its source is dropped.
    pub fn into_buffers(self) -> ReaderBuffers {
        let (events, out) = self.extraction.into_parts();
        ReaderBuffers {
            out,
            ..events.into_buffers()
        }
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.extraction.next().await
    }
}
