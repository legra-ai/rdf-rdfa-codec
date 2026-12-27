//! What the XML readers tell about the encoding of a document.

mod readers;

use rdf_rdfa_codec::{Config, Error, ReaderBuffers};
use readers::pieces::Pieces;
use readers::{AnyReader, Host, config, limited};

const XML: [Host; 3] = [Host::Xml, Host::Xhtml, Host::Xhtml1];

const BODY: &str =
    "<html xmlns='http://www.w3.org/1999/xhtml'><head><title>a</title></head></html>";

/// The names that a reader tells once it has read `bytes`, and its error.
async fn names(
    host: Host,
    bytes: &[u8],
    piece: usize,
    config: &Config,
) -> (Option<&'static str>, Option<String>, Option<Error>) {
    let mut reader = AnyReader::with_buffers(
        host,
        Pieces::new(bytes, piece),
        config,
        ReaderBuffers::new(),
    );
    assert_eq!(
        (reader.encoding(), reader.declared_encoding()),
        (None, None)
    );
    let failure = loop {
        match reader.next().await {
            Ok(Some(_)) => {}
            Ok(None) => break None,
            Err(error) => break Some(error),
        }
    };
    let declared = reader.declared_encoding().map(str::to_owned);
    (reader.encoding().map(|it| it.name()), declared, failure)
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

#[tokio::test]
async fn the_readers_tell_both_encodings() {
    let named = |name: &str| format!("<?xml version='1.0' encoding='{name}'?>{BODY}");
    let koi8 = config("e").with_encoding("koi8-r".parse().unwrap());
    for (bytes, config, encoding, declared) in [
        (BODY.into(), config("e"), "UTF-8", None),
        (
            format!("<?xml version='1.0'?>{BODY}").into(),
            config("e"),
            "UTF-8",
            None,
        ),
        (named("Utf-8").into(), config("e"), "UTF-8", Some("Utf-8")),
        (
            named("latin1").into(),
            config("e"),
            "ISO-8859-1",
            Some("latin1"),
        ),
        (
            named("latin1").into(),
            koi8.clone(),
            "KOI8-R",
            Some("latin1"),
        ),
        (named("x-none").into(), koi8, "KOI8-R", Some("x-none")),
        (
            utf16(&format!("\u{FEFF}{}", named("utf-16"))),
            config("e"),
            "UTF-16LE",
            Some("utf-16"),
        ),
    ] {
        for host in XML {
            for piece in [1, 7, usize::MAX] {
                let (seen, name, failure) = names(host, &bytes, piece, &config).await;
                assert!(failure.is_none(), "{host:?}: {failure:?}");
                assert_eq!(
                    (seen, name.as_deref()),
                    (Some(encoding), declared),
                    "{host:?}"
                );
            }
        }
    }
}

#[tokio::test]
async fn the_readers_tell_them_after_an_error() {
    for host in XML {
        for piece in [1, usize::MAX] {
            let unknown = format!("<?xml version='1.0' encoding='x-none'?>{BODY}");
            let (seen, name, failure) = names(host, unknown.as_bytes(), piece, &config("e")).await;
            assert!(matches!(failure, Some(Error::Encoding(_))), "{failure:?}");
            assert_eq!((seen, name.as_deref()), (None, Some("x-none")));

            let wrong = b"<?xml version='1.0' encoding='utf-8'?><html>\xE9 </html>";
            let (seen, name, failure) = names(host, wrong, piece, &config("e")).await;
            assert!(matches!(failure, Some(Error::Encoding(_))), "{failure:?}");
            assert_eq!((seen, name.as_deref()), (Some("UTF-8"), Some("utf-8")));

            let long = format!("<?xml version='1.0' encoding='latin1'?>{BODY}");
            let (seen, name, failure) =
                names(host, long.as_bytes(), piece, &limited("e", 60)).await;
            assert!(
                matches!(failure, Some(Error::InputLimit { .. })),
                "{failure:?}"
            );
            assert_eq!(
                (seen, name.as_deref()),
                (Some("ISO-8859-1"), Some("latin1"))
            );
        }
    }
}

#[tokio::test]
async fn text_is_utf8_whatever_it_names() {
    for host in XML {
        for name in ["latin1", "x-none"] {
            let text = format!("<?xml version='1.0' encoding='{name}'?>{BODY}");
            let mut reader = AnyReader::from_text(host, &text, &config("e"));
            while reader.next().await.unwrap().is_some() {}
            assert_eq!(reader.encoding().map(|it| it.name()), Some("UTF-8"));
            assert_eq!(reader.declared_encoding(), Some(name));
        }
    }
}

/// XML 1.1 has its own message, and comes before its encoding.
#[tokio::test]
async fn another_version_of_xml_is_refused() {
    for host in XML {
        let text = format!("<?xml version='1.1' encoding='utf-8'?>{BODY}");
        let (_, name, failure) = names(host, text.as_bytes(), 9, &config("e")).await;
        let message = failure.unwrap().to_string();
        assert!(
            message.contains("another XML version than 1.0"),
            "{message}"
        );
        assert_eq!(name.as_deref(), Some("utf-8"));
    }
}
