//! The prefixes that a document declares.

mod readers;

use std::num::NonZeroUsize;

use rdf_rdfa_codec::{Config, Error, ReaderBuffers};
use readers::{AnyReader, Host, config};

fn keeping(bytes: usize) -> Config {
    config("prefixes").with_declared_prefixes(NonZeroUsize::new(bytes).unwrap())
}

fn page(attributes: &str, body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\" {attributes}><head><title>t</title></head>\
         <body>{body}</body></html>"
    )
}

/// The prefixes after the whole document.
async fn declared(host: Host, document: &str, config: &Config) -> Vec<(String, String)> {
    let mut reader =
        AnyReader::with_buffers(host, document.as_bytes(), config, ReaderBuffers::new());
    while reader.next().await.unwrap().is_some() {}
    reader.declared_prefixes()
}

fn pairs(expected: &[(&str, &str)]) -> Vec<(String, String)> {
    expected
        .iter()
        .map(|(label, namespace)| ((*label).to_owned(), (*namespace).to_owned()))
        .collect()
}

#[tokio::test]
async fn prefixes_come_in_document_order_with_their_first_namespace() {
    let document = page(
        "prefix=\"Shop: http://e.example/shop# b: http://b.example/\"",
        "<p prefix=\"a: rel# b: http://other.example/\">x</p>\
         <p prefix=\"shop: http://e.example/shop#\">y</p>",
    );
    for host in Host::ALL {
        assert_eq!(
            declared(host, &document, &keeping(4096)).await,
            pairs(&[
                ("shop", "http://e.example/shop#"),
                ("b", "http://b.example/"),
                ("a", "rel#"),
            ]),
            "{host:?}"
        );
    }
}

#[tokio::test]
async fn namespace_declarations_count_and_the_prefix_attribute_wins() {
    let document = page(
        "xmlns:a=\"http://a.example/\" xmlns:b=\"http://b.example/\" \
         prefix=\"a: http://wins.example/\"",
        "x",
    );
    for host in Host::ALL {
        assert_eq!(
            declared(host, &document, &keeping(4096)).await,
            pairs(&[("a", "http://wins.example/"), ("b", "http://b.example/"),]),
            "{host:?}"
        );
    }
}

#[tokio::test]
async fn nothing_is_kept_unless_asked_for() {
    let document = page("prefix=\"a: http://a.example/\"", "x");
    for host in Host::ALL {
        assert!(
            declared(host, &document, &config("prefixes"))
                .await
                .is_empty()
        );
        let undeclared = page("", "<p property=\"schema:name\">x</p>");
        assert!(declared(host, &undeclared, &keeping(4096)).await.is_empty());
    }
}

#[tokio::test]
async fn the_kept_bytes_are_bounded() {
    let elements: String = (0..50)
        .map(|n| format!("<p prefix=\"p{n}: http://{n}.example/\">x</p>"))
        .collect();
    let document = page("", &elements);
    for host in Host::ALL {
        let (_, end) = AnyReader::outcome(host, document.as_bytes(), &keeping(1024)).await;
        assert!(
            matches!(
                end,
                Some((Error::DeclaredPrefixLimit { limit: 1024 }, Some(_)))
            ),
            "{host:?} {end:?}"
        );
        assert_eq!(declared(host, &document, &keeping(65536)).await.len(), 50);
    }
}

#[tokio::test]
async fn a_document_does_not_inherit_the_prefixes_of_another() {
    let document = page("prefix=\"a: http://a.example/\"", "x");
    for host in Host::ALL {
        let config = keeping(4096);
        let (_, buffers) =
            AnyReader::read_in(host, document.as_bytes(), &config, ReaderBuffers::new()).await;
        let other = page("prefix=\"b: http://b.example/\"", "x");
        let mut reader = AnyReader::with_buffers(host, other.as_bytes(), &config, buffers);
        while reader.next().await.unwrap().is_some() {}
        assert_eq!(
            reader.declared_prefixes(),
            pairs(&[("b", "http://b.example/")])
        );
    }
}
