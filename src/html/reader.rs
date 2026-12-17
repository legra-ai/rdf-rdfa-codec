//! The public HTML+RDFa reader.

use rdf_structural_model::Triple;
use tokio::io::AsyncRead;

use super::events::HtmlEvents;
use crate::copy::PatternCopier;
use crate::extraction::Extraction;
use crate::{Config, Error};

/// Pulls statements from one HTML+RDFa 1.1 document.
///
/// The document is tokenized incrementally and RDFa statements are emitted
/// as soon as each element's context is known. The source is read on
/// demand, at most one 8 KiB slice ahead, only while the caller awaits
/// [`HtmlReader::next`]. Events before the body are held until the base IRI
/// is settled. `rdfa:copy` statements and pattern statements are held back
/// until the document ends. An error ends the document.
pub struct HtmlReader<R> {
    extraction: Extraction<HtmlEvents<R>>,
}

impl<R: AsyncRead + Unpin> HtmlReader<R> {
    pub fn new(source: R, config: &Config) -> Self {
        let copier = PatternCopier::new(config.max_bytes.get());
        Self {
            extraction: Extraction::with_copier(
                HtmlEvents::new(source, config.clone()),
                Some(copier),
            ),
        }
    }

    /// The next statement, or `None` once the document has ended.
    pub async fn next(&mut self) -> Result<Option<Triple>, Error> {
        self.extraction.next().await
    }
}
