//! XML and XHTML documents in encodings other than UTF-8.

mod readers;

use encoding_rs::Encoding;
use rdf_rdfa_codec::{
    CharacterEncoding, Config, DocumentPosition, EncodingError, Error, MemoryBudget,
};
use rdf_structural_model::Triple;
use readers::pieces::Pieces;
use readers::{AnyReader, Host, Outcome, config, limited};

/// How a test writes a document.
#[derive(Clone, Copy, Debug)]
enum Form {
    Utf8,
    Latin1,
    Utf16Be,
    Utf16Le,
    Table(&'static Encoding),
}

impl Form {
    fn table(name: &str) -> Self {
        Self::Table(Encoding::for_label(name.as_bytes()).unwrap())
    }

    fn encode(self, text: &str) -> Vec<u8> {
        match self {
            Self::Utf8 => text.into(),
            Self::Latin1 => text.chars().map(|c| u8::try_from(c).unwrap()).collect(),
            Self::Utf16Be => text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            Self::Utf16Le => text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
            Self::Table(encoding) => {
                let (bytes, _, unmappable) = encoding.encode(text);
                assert!(!unmappable, "{text}");
                bytes.into_owned()
            }
        }
    }
}

/// The hosts whose documents are XML.
const XML: [Host; 3] = [Host::Xml, Host::Xhtml, Host::Xhtml1];

/// A document with `word` in every place that takes characters, and `end`
/// before the end of its last element.
fn document(name: &str, word: &str, end: &str) -> String {
    format!(
        "<?xml version='1.0' encoding='{name}'?>\r\n<!-- {word} -->\n\
         <!DOCTYPE html [<!-- {word} --><!ENTITY e \"{word}&#x20AC;\">\
         <!ATTLIST i content CDATA '{word}'>]>\n\
         <html xmlns='http://www.w3.org/1999/xhtml' xmlns:e='http://e.org/{word}#'>\
         <head><base href='http://b/{word}'/><title property='e:{word}'>{word}</title></head>\n\
         <body><p about='#{word}' property='e:p' content='&e; {word}'/><?p {word}?>\n\
         <p property='e:p'>{long}\n&e; {word}</p><i property='e:p'/>\n\
         <p property='e:l' datatype='rdf:XMLLiteral'>{word}<b title='{word}'>&e;</b>\
         <!-- {word} --><![CDATA[{word}]]></p>{end}</body></html>",
        long = format!("{word} ").repeat(300),
    )
}

async fn read(host: Host, bytes: &[u8], piece: usize, config: &Config) -> Outcome {
    AnyReader::outcome(host, Pieces::new(bytes, piece), config).await
}

async fn triples(host: Host, bytes: &[u8], piece: usize, config: &Config) -> Vec<Triple> {
    let (triples, failure) = read(host, bytes, piece, config).await;
    assert!(failure.is_none(), "{host:?} {piece}: {failure:?}");
    triples
}

/// The document gives the statements of the same one in UTF-8, however it
/// arrives and whatever the budget, and an error in it is at the same
/// characters.
async fn same_as_utf8(form: Form, mark: &[u8], name: &str, word: &str) {
    for host in XML {
        let utf8 = document("UTF-8", word, "");
        let expected = triples(host, utf8.as_bytes(), usize::MAX, &config("e")).await;
        assert_eq!(expected.len(), 5);
        let broken = document(name, word, "§<p about='[x'/>");
        let (before, after) = broken.split_once('§').unwrap();
        let start = [mark, &form.encode(before)].concat();
        let place = DocumentPosition::new(
            start.len() as u64,
            DocumentPosition::START.after(before.as_bytes()).line(),
        );
        let broken = [start, form.encode(after)].concat();
        let bytes = [mark, &form.encode(&document(name, word, ""))].concat();
        for budget in [512, 4096] {
            let config = config("e")
                .with_memory_budget(MemoryBudget::new(budget))
                .unwrap();
            for piece in [1, 3, 1000, usize::MAX] {
                let seen = triples(host, &bytes, piece, &config).await;
                assert_eq!(seen, expected, "{host:?} {name}, {budget}, {piece}");
                let (seen, failure) = read(host, &broken, piece, &config).await;
                assert_eq!(seen, expected);
                assert_eq!(failure.unwrap().1, Some(place), "{host:?} {name}");
            }
        }
    }
}

#[tokio::test]
async fn single_byte_encodings() {
    same_as_utf8(Form::Utf8, b"", "US-ASCII", "word").await;
    same_as_utf8(Form::Utf8, b"\xEF\xBB\xBF", "UTF-8", "wórd").await;
    same_as_utf8(Form::Latin1, b"", "ISO-8859-1", "Größe").await;
    for (name, word) in [("windows-1252", "Œuvre"), ("ISO-8859-5", "слово")] {
        same_as_utf8(Form::table(name), b"", name, word).await;
    }
}

#[tokio::test]
async fn multi_byte_encodings() {
    same_as_utf8(Form::Utf8, b"", "UTF-8", "aé中𠀀b").await;
    same_as_utf8(Form::table("Shift_JIS"), b"", "Shift_JIS", "日本語カナ").await;
    same_as_utf8(Form::table("EUC-KR"), b"", "EUC-KR", "한국어").await;
    let word = "aé中𠀀b";
    same_as_utf8(Form::Utf16Be, b"\xFE\xFF", "UTF-16", word).await;
    same_as_utf8(Form::Utf16Le, b"\xFF\xFE", "utf-16", word).await;
    same_as_utf8(Form::Utf16Le, b"", "UTF-16LE", word).await;
}

/// RFC 7303, section 3: a byte order mark, then the caller's encoding, then
/// the XML declaration.
#[tokio::test]
async fn the_encoding_of_the_caller() {
    let text = document("ISO-8859-1", "слово", "");
    let utf8 = document("UTF-8", "слово", "");
    for host in XML {
        let expected = triples(host, utf8.as_bytes(), usize::MAX, &config("e")).await;
        for (given, mark, form) in [
            ("utf-8", &b""[..], Form::Utf8),
            ("koi8-r", b"", Form::table("koi8-r")),
            ("utf-16", b"", Form::Utf16Be),
            ("koi8-r", b"\xEF\xBB\xBF", Form::Utf8),
            ("utf-8", b"\xFF\xFE", Form::Utf16Le),
        ] {
            let bytes = [mark, &form.encode(&text)].concat();
            let config = config("e").with_encoding(given.parse().unwrap());
            for piece in [1, usize::MAX] {
                let seen = triples(host, &bytes, piece, &config).await;
                assert_eq!(seen, expected, "{given}");
            }
        }
    }
}

/// Text that was decoded before the reader gets it still declares the
/// encoding that it is no longer in.
#[tokio::test]
async fn the_declaration_does_not_count_for_decoded_text() {
    async fn from_text(host: Host, text: &str, config: &Config) -> Vec<Triple> {
        let mut reader = AnyReader::from_text(host, text, config);
        let mut triples = Vec::new();
        while let Some(triple) = reader.next().await.unwrap() {
            triples.push(triple);
        }
        triples
    }
    let word = "é中𠀀";
    let utf8 = document("UTF-8", word, "");
    let given = config("e").with_encoding("koi8-r".parse().unwrap());
    let utf8_config = config("e").with_encoding(CharacterEncoding::UTF_8);
    for host in XML {
        let expected = triples(host, utf8.as_bytes(), usize::MAX, &config("e")).await;
        for name in [
            "ISO-8859-1",
            "Shift_JIS",
            "UTF-16",
            "UTF-16LE",
            "US-ASCII",
            "x-unknown",
        ] {
            for mark in ["", "\u{FEFF}"] {
                let text = format!("{mark}{}", document(name, word, ""));
                for config in [&config("e"), &given] {
                    let seen = from_text(host, &text, config).await;
                    assert_eq!(seen, expected, "{host:?} {name}, {mark:?}");
                }
                for piece in [1, usize::MAX] {
                    let seen = triples(host, text.as_bytes(), piece, &utf8_config).await;
                    assert_eq!(seen, expected, "{host:?} {name}, {mark:?}, {piece}");
                }
            }
        }
    }
    let html = "\u{FEFF}<p property='dc:x'>é</p>";
    assert_eq!(from_text(Host::Html, html, &given).await.len(), 1);
}

#[tokio::test]
async fn html_is_read_in_utf8_only() {
    let html = "<p property='dc:x'>a</p>".as_bytes();
    let given = |name: &str| config("e").with_encoding(name.parse().unwrap());
    assert_eq!(triples(Host::Html, html, 9, &given("utf-8")).await.len(), 1);
    let (seen, failure) = read(Host::Html, html, 9, &given("koi8-r")).await;
    assert!(seen.is_empty());
    assert!(matches!(failure, Some((Error::Unsupported(_), _))));
}

#[tokio::test]
async fn wrong_bytes_are_reported_where_they_are() {
    for (form, name, wrong) in [
        (Form::Utf8, "UTF-8", &b"\xC3("[..]),
        (Form::Utf8, "UTF-8", b"\xE4\xB8"),
        (Form::Utf8, "US-ASCII", b"\xE9 "),
        (Form::table("Shift_JIS"), "Shift_JIS", b"\x82<"),
        (Form::Utf16Le, "UTF-16LE", b"\x00\xD8<\0"),
        (Form::Utf16Le, "UTF-16LE", b"<"),
    ] {
        for (before, text) in [("", "<p title='\n"), ("<b/>", "\ntext\n "), ("", "<!--\n")] {
            let head = format!(
                "<?xml version='1.0' encoding='{name}'?>\n\
                 <html xmlns='http://www.w3.org/1999/xhtml'><head/><body>{before}"
            );
            let mut bytes = form.encode(&format!("{head}{text}"));
            let offset = bytes.len() as u64;
            bytes.extend(wrong);
            for host in XML {
                for piece in [1, 2, usize::MAX] {
                    let (_, failure) = read(host, &bytes, piece, &config("e")).await;
                    let Some((Error::Encoding(error), at)) = failure else {
                        panic!("{host:?} {name}, {text:?}, {piece}: {failure:?}")
                    };
                    let expected = EncodingError::Malformed {
                        encoding: name.parse().unwrap(),
                        byte_offset: offset,
                        line: (2 + text.matches('\n').count() as u64).try_into().unwrap(),
                    };
                    assert_eq!(error, expected);
                    // The reader itself names the start of the XML event.
                    let event = form.encode(&head).len();
                    assert_eq!(at.unwrap().byte_offset(), event as u64);
                }
            }
        }
    }
}

#[tokio::test]
async fn names_that_cannot_be_right_are_refused() {
    let refused = |bytes: Vec<u8>| async move {
        let mut errors = Vec::new();
        for host in XML {
            for piece in [1, usize::MAX] {
                let (_, failure) = read(host, &bytes, piece, &config("e")).await;
                let (error, at) = failure.unwrap();
                assert_eq!(at, Some(DocumentPosition::START), "{error}");
                errors.push(error);
            }
        }
        errors.dedup_by_key(|error| error.to_string());
        assert_eq!(errors.len(), 1);
        errors.remove(0)
    };
    let error = refused(document("x-unknown", "e", "").into()).await;
    assert!(
        matches!(error, Error::Encoding(EncodingError::Unsupported { name }) if &*name == "x-unknown")
    );
    for bytes in [
        document("UTF-16", "e", "").into_bytes(),
        [&b"\xEF\xBB\xBF"[..], document("latin1", "e", "").as_bytes()].concat(),
        Form::Utf16Le.encode(&document("UTF-8", "e", "")),
    ] {
        let error = refused(bytes).await;
        assert!(
            matches!(error, Error::Encoding(EncodingError::Contradiction { .. })),
            "{error:?}"
        );
    }
    // What precedes an XML declaration makes it none.
    for (name, fits) in [("ISO-8859-1", false), ("utf-8", true)] {
        let bytes = format!("\n{}", document(name, "e", ""));
        let (_, failure) = read(Host::Xml, bytes.as_bytes(), 9, &config("e")).await;
        assert_eq!(failure.is_none(), fits, "{failure:?}");
    }
}

/// The limit counts the bytes of the document, not those of its text.
#[tokio::test]
async fn the_document_limit_counts_the_source() {
    for (form, name) in [(Form::Utf16Le, "UTF-16LE"), (Form::Latin1, "ISO-8859-1")] {
        let bytes = form.encode(&document(name, "é", ""));
        for host in XML {
            for piece in [1, usize::MAX] {
                let exact = limited("e", bytes.len());
                assert_eq!(triples(host, &bytes, piece, &exact).await.len(), 5);
                for short in [1, 2, 3, 500] {
                    let limit = bytes.len() - short;
                    let (_, failure) = read(host, &bytes, piece, &limited("e", limit)).await;
                    let (error, _) = failure.unwrap();
                    assert!(
                        matches!(error, Error::InputLimit { limit: l } if l == limit),
                        "{host:?} {name} {piece} {short}: {error:?}"
                    );
                }
            }
        }
    }
}

/// UTF-8 is checked event by event, so a wrong byte never gets into a
/// statement, whatever follows it, and the first one is reported.
#[tokio::test]
async fn no_statement_has_wrong_bytes() {
    let good = "<p property='e:p'>first</p>";
    for (before, after) in [
        ("<p property='e:p'>\né", "a</p>"),
        ("<p property='e:p' content='\né", "'/>"),
        ("<p property='e:p' datatype='rdf:XMLLiteral'><b/>\n", "</p>"),
        (
            "<p property='e:p' datatype='rdf:XMLLiteral'><b title='",
            "'/></p>",
        ),
        ("<p property='e:p'><!-- \n", " --></p>"),
        ("<p property='e:p'><?p \n", "?></p>"),
        ("<p property='e:p'><![CDATA[\n", "]]></p>"),
        ("<p property='e:", "'>a</p>"),
        ("<p property='e:p'>a</p", ">"),
        ("<p property='e:p'>a</p></body></html>\n<!--", "-->"),
        ("<p property='e:p'>a</p></body></html>\n", ""),
    ] {
        let head = "<html xmlns='http://www.w3.org/1999/xhtml'><head/><body>";
        let start = format!("{head}{good}{before}");
        for wrong in [
            &b"\xC3"[..],
            b"\xFF",
            b"\xE4\xB8",
            b"\xED\xA0\x80",
            b"\xC0\xAF",
        ] {
            let bytes = [start.as_bytes(), wrong, after.as_bytes(), b"\xFF"].concat();
            for host in XML {
                for piece in [1, 2, 7, usize::MAX] {
                    let (seen, failure) = read(host, &bytes, piece, &config("e")).await;
                    let context = format!("{host:?} {before:?} {wrong:?} {piece}");
                    let Some((Error::Encoding(error), _)) = failure else {
                        panic!("{context}: {failure:?}")
                    };
                    let expected = EncodingError::Malformed {
                        encoding: CharacterEncoding::UTF_8,
                        byte_offset: start.len() as u64,
                        line: (1 + start.matches('\n').count() as u64).try_into().unwrap(),
                    };
                    assert_eq!(error, expected, "{context}");
                    let complete = 1 + usize::from(before.contains("</p>"));
                    assert_eq!(seen.len(), complete, "{context}: {seen:?}");
                }
            }
        }
    }
}

/// A source that fails within a character says nothing about the document.
#[tokio::test]
async fn a_source_that_fails_is_no_wrong_encoding() {
    let head = "<html xmlns='http://www.w3.org/1999/xhtml'><head/><body><p property='e:p'>";
    let bytes = [head.as_bytes(), b"\xE4\xB8"].concat();
    for host in XML {
        for piece in [1, usize::MAX] {
            let source = Pieces::new(&bytes, piece).failing();
            let (_, failure) = AnyReader::outcome(host, source, &config("e")).await;
            assert!(matches!(failure, Some((Error::Io(_), _))), "{failure:?}");
        }
    }
}
