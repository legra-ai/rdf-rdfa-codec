//! Documents whose location nobody knows.

mod readers;

use std::num::NonZeroUsize;

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, Error};
use rdf_structural_model::{Subject, Term};
use readers::{AnyReader, Host, Outcome};

fn config() -> Config {
    Config::without_base(
        ByteLimit::new(NonZeroUsize::new(1 << 20).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(Iri::parse_owned("urn:scope".to_owned()).unwrap())
}

async fn read(host: Host, document: &str) -> Outcome {
    AnyReader::outcome(host, document.as_bytes(), &config()).await
}

fn page(head: &str, body: &str) -> String {
    format!(
        "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><title>t</title>{head}</head>\
         <body>{body}</body></html>"
    )
}

/// The one statement of `outcome`, as its subject, predicate and object.
fn only(outcome: Outcome) -> (String, String, String) {
    let (triples, end) = outcome;
    assert!(end.is_none(), "{end:?}");
    let [triple] = &triples[..] else {
        panic!("{triples:?}");
    };
    (
        match triple.subject() {
            Subject::Iri(iri) => iri.as_str().to_owned(),
            other => format!("{other:?}"),
        },
        triple.predicate().as_str().to_owned(),
        match triple.object() {
            Term::Iri(iri) => iri.as_str().to_owned(),
            other => format!("{other:?}"),
        },
    )
}

/// The reference that ended the reading of `outcome`, and where.
fn refused(outcome: Outcome) -> (String, u64) {
    let (triples, end) = outcome;
    assert!(triples.is_empty(), "{triples:?}");
    match end {
        Some((Error::RelativeIri { reference }, Some(position))) => {
            (reference.into(), position.byte_offset())
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn absolute_iris_need_no_base_and_stay_as_written() {
    for host in Host::ALL {
        let document = page(
            "",
            "<p about=\"http://a.example/x/../b\" property=\"schema:url\" \
             resource=\"HTTP://b.example/./c\"></p>",
        );
        let (subject, predicate, object) = only(read(host, &document).await);
        assert_eq!(subject, "http://a.example/x/../b", "{host:?}");
        assert_eq!(predicate, "http://schema.org/url");
        assert_eq!(object, "HTTP://b.example/./c", "{host:?}");
    }
}

#[tokio::test]
async fn a_base_and_a_namespace_stay_as_written() {
    for host in Host::ALL {
        let document = page(
            "",
            "<p prefix=\"d: http://a.example/x/../n#\" about=\"d:s\" property=\"d:p\" \
             resource=\"http://a.example/x/..\"></p>",
        );
        assert_eq!(
            only(read(host, &document).await),
            (
                "http://a.example/x/../n#s".to_owned(),
                "http://a.example/x/../n#p".to_owned(),
                "http://a.example/x/..".to_owned()
            ),
            "{host:?}"
        );
    }
}

#[tokio::test]
async fn a_relative_iri_in_a_statement_is_an_error() {
    for (body, reference) in [
        ("<p property=\"schema:name\">x</p>", ""),
        ("<p about=\"#me\" property=\"schema:name\">x</p>", "#me"),
        (
            "<p about=\"urn:a\" property=\"schema:url\" resource=\"b/c\"></p>",
            "b/c",
        ),
        ("<p about=\"urn:a\" rel=\"schema:url\" href=\"d\"></p>", "d"),
        ("<p about=\"urn:a\" rev=\"schema:url\" href=\"d\"></p>", "d"),
        ("<p about=\"e\" typeof=\"schema:Thing\"></p>", "e"),
        (
            "<p about=\"urn:a\" vocab=\"terms#\" property=\"name\">x</p>",
            "terms#",
        ),
        ("<p about=\"urn:a\" vocab=\"http://v.example/\"></p>", ""),
        (
            "<p about=\"urn:a\" prefix=\"r: rel#\" property=\"r:p\">x</p>",
            "rel#p",
        ),
        (
            "<p about=\"[r:s]\" prefix=\"r: rel#\" property=\"schema:name\">x</p>",
            "rel#s",
        ),
    ] {
        for host in Host::ALL {
            let document = page("", body);
            let (found, _) = refused(read(host, &document).await);
            assert_eq!(found, reference, "{host:?} {body}");
        }
    }
}

#[tokio::test]
async fn a_relative_link_without_a_statement_is_no_error() {
    for host in Host::ALL {
        let document = page(
            "",
            "<a href=\"next.html\">next</a><img src=\"a.png\"></img>\
             <a rel=\"nofollow\" href=\"/x\">x</a><div about=\"y\"></div>\
             <p about=\"urn:a\" property=\"schema:name\">x</p>",
        );
        let (subject, ..) = only(read(host, &document).await);
        assert!(subject.contains("urn:a"), "{host:?} {subject}");
    }
}

#[tokio::test]
async fn a_list_of_an_unknown_subject_is_an_error() {
    for host in Host::ALL {
        let document = page(
            "",
            "<p inlist=\"\" property=\"schema:name\" content=\"x\"></p>",
        );
        let (_, end) = read(host, &document).await;
        assert!(
            matches!(&end, Some((Error::RelativeIri { reference }, Some(_))) if reference.is_empty()),
            "{host:?} {end:?}"
        );
    }
}

#[tokio::test]
async fn the_error_is_at_the_element_that_needs_the_base() {
    let body = "<a href=\"z\">z</a><p about=\"urn:a\" rel=\"schema:url\" href=\"d\"></p>";
    for host in Host::ALL {
        let document = page("", body);
        let (_, offset) = refused(read(host, &document).await);
        let place = document.find("<p about").unwrap() as u64;
        assert_eq!(offset, place, "{host:?}");
    }
}

#[tokio::test]
async fn the_document_can_set_an_absolute_base() {
    let body = "<p about=\"#me\" property=\"schema:name\">x</p>";
    for host in [Host::Html, Host::Xhtml, Host::Xhtml1] {
        let document = page("<base href=\"http://a.example/dir/doc\"></base>", body);
        let (subject, ..) = only(read(host, &document).await);
        assert!(subject.contains("http://a.example/dir/doc#me"), "{subject}");
    }
    let document = "<x xml:base=\"http://a.example/dir/doc\"><p about=\"#me\" \
                    property=\"schema:name\">x</p></x>";
    let (subject, ..) = only(read(Host::Xml, document).await);
    assert!(subject.contains("http://a.example/dir/doc#me"), "{subject}");
}

#[tokio::test]
async fn a_relative_base_leaves_the_base_unknown() {
    let harmless = "<p about=\"urn:a\" property=\"schema:name\">x</p>";
    let relative = "<p about=\"b\" property=\"schema:name\">x</p>";
    for host in [Host::Html, Host::Xhtml, Host::Xhtml1] {
        let head = "<base href=\"/dir/\"></base>";
        only(read(host, &page(head, harmless)).await);
        let (reference, _) = refused(read(host, &page(head, relative)).await);
        assert_eq!(reference, "b", "{host:?}");
    }
    let wrapped = |body: &str| format!("<x xml:base=\"/dir/\">{body}</x>");
    only(read(Host::Xml, &wrapped(harmless)).await);
    let (reference, _) = refused(read(Host::Xml, &wrapped(relative)).await);
    assert_eq!(reference, "b");
}

/// Relative prefixes resolve against the document's location, which a
/// `<base>` does not tell.
#[tokio::test]
async fn a_base_element_does_not_tell_the_location() {
    let head = "<base href=\"http://a.example/\"></base>";
    let body = "<p about=\"urn:a\" prefix=\"r: rel#\" property=\"r:p\">x</p>";
    for host in [Host::Html, Host::Xhtml, Host::Xhtml1] {
        let (reference, _) = refused(read(host, &page(head, body)).await);
        assert_eq!(reference, "rel#p", "{host:?}");
    }
}

/// A reference without a path takes the path of the base as it is written
/// (RFC 3986 section 5.2.2).
#[tokio::test]
async fn a_base_keeps_its_dot_segments() {
    let base = "http://e.org/a/../b";
    let config = Config::new(
        Iri::parse_owned(base.to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(1 << 20).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    );
    let document = page(
        "",
        "<p about=\"\" property=\"schema:url\" resource=\"#f\"></p>",
    );
    for host in Host::ALL {
        let (subject, _, object) =
            only(AnyReader::outcome(host, document.as_bytes(), &config).await);
        assert_eq!([subject, object], [base.to_owned(), format!("{base}#f")]);
    }
}

/// What follows the last slash of the base is replaced before dot segments
/// are removed (RFC 3986 section 5.2.3), so `..` there goes nowhere.
#[tokio::test]
async fn a_last_segment_of_dots_in_the_base_is_replaced() {
    let config = Config::new(
        Iri::parse_owned("http://e.org/a/b/..".to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(1 << 20).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    );
    let document = page(
        "",
        "<p about=\"x\" property=\"schema:url\" resource=\"../x\"></p>",
    );
    for host in Host::ALL {
        let (subject, _, object) =
            only(AnyReader::outcome(host, document.as_bytes(), &config).await);
        assert_eq!(
            [subject, object],
            ["http://e.org/a/b/x", "http://e.org/a/x"]
        );
    }
}
