//! Readers for documents that are already decoded.

use crate::{CharacterEncoding, Config, HtmlReader, Xhtml1Reader, XhtmlReader, XmlReader};

impl<'a> HtmlReader<&'a [u8]> {
    /// Read a document that is already decoded, such as a `String`.
    ///
    /// The text is read as what it is, whatever encoding its `<meta>` or
    /// [`Config::with_encoding`] names. A byte order mark at its start is
    /// passed. Positions count the bytes of `text`.
    pub fn from_text(text: &'a str, config: &Config) -> Self {
        Self::new(
            text.as_bytes(),
            &config.clone().with_encoding(CharacterEncoding::UTF_8),
        )
    }
}

impl<'a> XhtmlReader<&'a [u8]> {
    /// Read a document that is already decoded, such as a `String`.
    ///
    /// The text is read as what it is, whatever encoding its XML declaration
    /// or [`Config::with_encoding`] names. A byte order mark at its start is
    /// passed. Positions count the bytes of `text`.
    pub fn from_text(text: &'a str, config: &Config) -> Self {
        Self::new(
            text.as_bytes(),
            &config.clone().with_encoding(CharacterEncoding::UTF_8),
        )
    }
}

impl<'a> Xhtml1Reader<&'a [u8]> {
    /// Read a document that is already decoded, such as a `String`.
    ///
    /// The text is read as what it is, whatever encoding its XML declaration
    /// or [`Config::with_encoding`] names. A byte order mark at its start is
    /// passed. Positions count the bytes of `text`.
    pub fn from_text(text: &'a str, config: &Config) -> Self {
        Self::new(
            text.as_bytes(),
            &config.clone().with_encoding(CharacterEncoding::UTF_8),
        )
    }
}

impl<'a> XmlReader<&'a [u8]> {
    /// Read a document that is already decoded, such as a `String`.
    ///
    /// The text is read as what it is, whatever encoding its XML declaration
    /// or [`Config::with_encoding`] names. A byte order mark at its start is
    /// passed. Positions count the bytes of `text`.
    pub fn from_text(text: &'a str, config: &Config) -> Self {
        Self::new(
            text.as_bytes(),
            &config.clone().with_encoding(CharacterEncoding::UTF_8),
        )
    }
}
