//! What the name of an encoding means in HTML.

use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE, WINDOWS_1252, X_USER_DEFINED};
use xml_input::{CharacterEncoding, EncodingError};

/// An encoding that the Encoding Standard has a name for. That can be another
/// one than the name means in XML: `ISO-8859-1` stands for windows-1252.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Label(&'static Encoding);

impl Label {
    /// The meaning of a name in the document itself. As it could be read,
    /// it cannot be in UTF-16, and is in UTF-8 then.
    pub(super) fn of_document(name: &str) -> Option<Self> {
        let encoding = Encoding::for_label(name.as_bytes())?;
        Some(Self(if [UTF_16BE, UTF_16LE].contains(&encoding) {
            UTF_8
        } else if encoding == X_USER_DEFINED {
            WINDOWS_1252
        } else {
            encoding
        }))
    }

    /// What `encoding`, which the caller took from a `Content-Type`, means.
    pub(super) fn of_caller(encoding: CharacterEncoding) -> CharacterEncoding {
        // The standard has no name for UTF-16 without a byte order.
        if Self::is_utf16(encoding) {
            return encoding;
        }
        Encoding::for_label(encoding.name().as_bytes())
            .and_then(|html| html.name().parse().ok())
            .unwrap_or(encoding)
    }

    /// Whether `encoding` is UTF-16, whatever the byte order.
    pub(super) fn is_utf16(encoding: CharacterEncoding) -> bool {
        encoding.name().starts_with("UTF-16")
    }

    /// The encoding, if it can be read. `name` is what the document has.
    pub(super) fn encoding(self, name: &str) -> Result<CharacterEncoding, EncodingError> {
        let unsupported = |_| EncodingError::Unsupported { name: name.into() };
        self.0.name().parse().map_err(unsupported)
    }
}
