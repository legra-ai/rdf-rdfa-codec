//! What an HTML page gives, and pages in every encoding.

#![allow(dead_code, reason = "not every test file uses all of this")]

use encoding_rs::Encoding;
use rdf_rdfa_codec::{Config, EncodingError, Error, HtmlReader, MemoryBudget};
use rdf_structural_model::Term;
use tokio::io::AsyncRead;

use crate::readers::config;
use crate::readers::pieces::Pieces;

/// What a page gives.
#[derive(Debug, PartialEq)]
pub struct Page {
    pub texts: Vec<String>,
    pub encoding: Option<&'static str>,
    pub declared: Option<String>,
    /// The error and the place of the reader.
    pub failure: Option<(String, u64)>,
}

impl Page {
    /// Reads `bytes` in pieces of several sizes, which all give the same.
    pub async fn read(bytes: &[u8], config: &Config) -> Self {
        let mut pages = Vec::new();
        for budget in [512, 8192] {
            let config = config.clone();
            let config = config.with_memory_budget(MemoryBudget::new(budget));
            let config = config.unwrap();
            let sizes = [1, 2, 3, 7, 100, 1023, 1024, usize::MAX];
            // Small pieces of a long page take long.
            let skipped = if bytes.len() > 5000 { 3 } else { 0 };
            for piece in &sizes[skipped..] {
                let source = Pieces::new(bytes, *piece).waiting();
                pages.push(Self::of(HtmlReader::new(source, &config)).await);
            }
        }
        for page in &pages {
            assert_eq!(*page, pages[0]);
        }
        pages.remove(0)
    }

    pub async fn of<R: AsyncRead + Unpin>(mut reader: HtmlReader<R>) -> Self {
        assert_eq!(
            (reader.encoding(), reader.declared_encoding()),
            (None, None)
        );
        let mut texts = Vec::new();
        let failure = loop {
            match reader.next().await {
                Ok(Some(triple)) => match triple.object() {
                    Term::Literal(text) => texts.push(text.lexical().to_owned()),
                    other => panic!("{other:?}"),
                },
                Ok(None) => break None,
                Err(error) => {
                    let place = reader.error_position().unwrap();
                    break Some((format!("{error:?}"), place.byte_offset()));
                }
            }
        };
        Self {
            texts,
            encoding: reader.encoding().map(|it| it.name()),
            declared: reader.declared_encoding().map(str::to_owned),
            failure,
        }
    }

    /// The page was read without an error.
    pub fn check(&self, text: &str, encoding: &str, declared: Option<&str>) {
        assert_eq!(self.failure, None);
        assert_eq!(self.texts, [text]);
        assert_eq!(self.encoding, Some(encoding));
        assert_eq!(self.declared.as_deref(), declared);
    }
}

pub fn given(encoding: &str) -> Config {
    config("e").with_encoding(encoding.parse().unwrap())
}

/// `text` as the Encoding Standard writes it.
pub fn encode(name: &str, text: &str) -> Vec<u8> {
    let (bytes, used, unmappable) = Encoding::for_label(name.as_bytes()).unwrap().encode(text);
    assert!(!unmappable && used.name() == Encoding::for_label(name.as_bytes()).unwrap().name());
    bytes.into_owned()
}

pub fn utf16(text: &str, bytes: fn(u16) -> [u8; 2]) -> Vec<u8> {
    text.encode_utf16().flat_map(bytes).collect()
}

/// A page with `head` before a statement about `text`.
pub fn page(head: &str, text: &str) -> String {
    format!("<!DOCTYPE html>{head}<body>\n<p property='dc:title'>{text}</p>")
}

pub fn malformed(encoding: &str, byte_offset: usize, line: u64) -> String {
    let error = Error::Encoding(EncodingError::Malformed {
        encoding: encoding.parse().unwrap(),
        byte_offset: byte_offset as u64,
        line: line.try_into().unwrap(),
    });
    format!("{error:?}")
}
