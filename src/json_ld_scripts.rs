//! [`JsonLdScripts`] — the JSON-LD in a document, which RDFa leaves out.

use rdf_structural_model::DocumentPosition;

/// The `<script type="application/ld+json">` elements that a reader passed
/// over. They can hold statements, but not in RDFa, so a program that wants
/// all statements of the document has to read them with a JSON-LD reader.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct JsonLdScripts {
    count: u64,
    first: Option<DocumentPosition>,
}

impl JsonLdScripts {
    pub(crate) fn add(&mut self, position: DocumentPosition) {
        self.count += 1;
        self.first.get_or_insert(position);
    }

    /// Whether `media_type`, the value of a `type` attribute, is JSON-LD,
    /// with or without parameters.
    pub(crate) fn is_media_type(media_type: &str) -> bool {
        media_type
            .split(';')
            .next()
            .is_some_and(|essence| essence.trim().eq_ignore_ascii_case("application/ld+json"))
    }

    /// The number of scripts.
    #[must_use]
    pub const fn count(self) -> u64 {
        self.count
    }

    /// Where the start tag of the first one begins.
    #[must_use]
    pub const fn first(self) -> Option<DocumentPosition> {
        self.first
    }
}
