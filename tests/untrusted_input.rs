//! Documents made to exhaust or confuse a reader end in a typed error.

mod readers;

use std::fmt::Write;
use std::num::NonZeroUsize;

use rdf_rdfa_codec::{Config, Error};
use readers::pieces::Pieces;
use readers::{AnyReader, Host, Outcome, config, limited};

const OPEN: &str = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><body>";
const MAX: usize = 1 << 26;

fn size(value: usize) -> NonZeroUsize {
    NonZeroUsize::new(value).unwrap()
}

async fn read(host: Host, document: &str, config: &Config) -> Outcome {
    AnyReader::outcome(host, document.as_bytes(), config).await
}

/// The error that ends a document. It has a place.
async fn error(host: Host, document: &str) -> Error {
    let (_, end) = read(host, document, &limited("untrusted", MAX)).await;
    let (error, position) = end.unwrap_or_else(|| panic!("{host:?} read the document"));
    assert!(position.is_some());
    error
}

#[tokio::test]
async fn deep_nesting_ends_at_the_depth_limit() {
    for host in Host::ALL {
        for open in ["<b>", "<svg>", "<template>", "<b rel='dc:x'>"] {
            for start in [OPEN, "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head>"] {
                let document = format!("{start}{}", open.repeat(200_000));
                let error = error(host, &document).await;
                assert!(
                    matches!(error, Error::DepthLimit { limit: 64 }),
                    "{host:?} {open}: {error}"
                );
            }
        }
    }
}

/// One token can be as long as the document may be.
#[tokio::test]
async fn huge_tokens_end_at_the_input_limit() {
    let long = "a".repeat(1 << 20);
    for host in Host::ALL {
        for open in [
            "<p ",
            "<p title='",
            "<",
            "<!--",
            "<!DOCTYPE ",
            "text",
            "&",
            "<?",
        ] {
            let document = format!("{OPEN}{open}{long}");
            let config = limited("untrusted", 1 << 18);
            let (_, end) = read(host, &document, &config).await;
            let (error, _) = end.unwrap();
            assert!(
                matches!(error, Error::InputLimit { limit: 262_144 }),
                "{host:?} {open}: {error}"
            );
        }
    }
}

#[tokio::test]
async fn many_attributes_end_at_the_attribute_limit() {
    let mut attributes = String::new();
    for index in 0..200_000 {
        write!(attributes, " a{index}").unwrap();
    }
    for (document, limited) in [
        (format!("<p{attributes}>"), true),
        // Without an end, at the end of the document.
        (format!("<p{attributes}"), true),
        (format!("</p{attributes}>"), true),
        (format!("<p{}>", &attributes[..1_024 * 4]), false),
        (format!("<!-- <p{attributes}> -->"), false),
        (format!("<p title='{attributes}'>"), false),
        (format!("<script> <p{attributes}></script>"), false),
    ] {
        let config = config("untrusted");
        let mut outcomes = Vec::new();
        for piece in [100, 8_192, document.len()] {
            let source = Pieces::new(document.as_bytes(), piece);
            let (_, end) = AnyReader::outcome(Host::Html, source, &config).await;
            outcomes.push(end.map(|(error, position)| (error.to_string(), position)));
        }
        outcomes.dedup();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].is_some(), limited, "{}", &document[..20]);
    }
    let error = error(Host::Html, &format!("<p{attributes}>")).await;
    assert!(matches!(error, Error::AttributeLimit { limit: 1024 }));
}

#[tokio::test]
async fn many_prefixes_end_at_the_prefix_limit() {
    let mut declarations = String::new();
    let mut nested = String::new();
    for index in 0..300 {
        write!(declarations, "p{index}: urn:x ").unwrap();
    }
    for index in 0..60 {
        write!(nested, "<b prefix='").unwrap();
        for prefix in 0..5 {
            write!(nested, "p{index}x{prefix}: urn:x ").unwrap();
        }
        nested.push_str("'>");
    }
    for host in Host::ALL {
        let at_once = format!("{OPEN}<p prefix='{declarations}'/>");
        for document in [at_once, format!("{OPEN}{nested}")] {
            let failure = error(host, &document).await;
            assert!(
                matches!(failure, Error::PrefixLimit { limit: 256 }),
                "{host:?}: {failure}"
            );
        }
        // Declarations that have ended do not count.
        let after = format!(
            "{OPEN}{}</body></html>",
            "<b prefix='a: urn:x b: urn:y'></b>".repeat(1_000)
        );
        assert!(read(host, &after, &config("untrusted")).await.1.is_none());
    }
}

/// Every term inside its element repeats a declared IRI.
#[tokio::test]
async fn declared_iris_have_a_length_limit() {
    let long = "x".repeat(5_000);
    for host in Host::ALL {
        for attribute in ["vocab='urn:", "prefix='a: urn:", "xmlns:a='urn:"] {
            let failure = error(host, &format!("{OPEN}<p {attribute}{long}'/>")).await;
            assert!(
                matches!(failure, Error::DeclaredIriLimit { limit: 4096 }),
                "{host:?} {attribute}: {failure}"
            );
        }
    }
    let step = format!("<b xml:base='{}/'>", "x".repeat(3_000));
    let document = format!("<a xml:base='http://b/'>{}", step.repeat(10));
    assert!(matches!(
        error(Host::Xml, &document).await,
        Error::DeclaredIriLimit { .. }
    ));
    for host in [Host::Html, Host::Xhtml, Host::Xhtml1] {
        let document = format!(
            "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head><base href='http://b/{long}'/>"
        );
        assert!(matches!(
            error(host, &document).await,
            Error::DeclaredIriLimit { .. }
        ));
    }
}

#[tokio::test]
async fn a_long_head_ends_at_the_head_limit() {
    let events = "<!-- --><meta>".repeat(50_000);
    assert!(matches!(
        error(Host::Html, &events).await,
        Error::HeadLimit { limit: 65_536 }
    ));
    // The lines of a script or style are one text.
    let document = format!(
        "<style>{}</style><p property='dc:x'>a",
        "a\n".repeat(100_000)
    );
    let (triples, end) = read(Host::Html, &document, &config("untrusted")).await;
    assert!(end.is_none());
    assert_eq!(triples.len(), 1);
}

/// One tag asks for its subject and value once for every predicate.
#[tokio::test]
async fn one_tag_ends_at_the_element_limit() {
    let long = "x".repeat(100_000);
    let names = "dc:x ".repeat(1_000);
    for host in Host::ALL {
        for tag in [
            format!("<p property='{names}' content='{long}'/>"),
            format!("<p property='{names}'>{long}</p>"),
            format!("<p about='urn:{long}' property='{names}' content='a'/>"),
            format!("<p about='urn:{long}' rel='{names}' resource='urn:a'/>"),
            format!("<p about='urn:{long}' rev='{names}' resource='urn:a'/>"),
            format!("<p about='urn:{long}' typeof='{names}'/>"),
            format!("<p inlist='' property='{names}' content='{long}'/>"),
        ] {
            let failure = error(host, &format!("{OPEN}{tag}")).await;
            assert!(
                matches!(failure, Error::ElementLimit { limit: 16_777_216 }),
                "{host:?}: {failure}"
            );
        }
        // A single statement is always given.
        let config = config("untrusted").with_element_limit(size(1));
        let document = format!("{OPEN}<p property='dc:x' content='{long}'/></body></html>");
        let (triples, end) = read(host, &document, &config).await;
        assert!(end.is_none() && triples.len() == 1, "{host:?}");
    }
}

/// A small document cannot be made to expand without end.
#[tokio::test]
async fn repetition_ends_at_the_expansion_limit() {
    let long = "x".repeat(100_000);
    let nothing = "<i about='urn:a'></i>";
    let unknown = "unknown ".repeat(100_000);
    let mut lists = String::new();
    for index in 0..1_000 {
        write!(lists, "dc:p{index} ").unwrap();
    }
    for host in Host::ALL {
        for (open, member) in [
            // The subject, for each child.
            (
                format!("<p about='urn:{long}'>"),
                "<b property='dc:x' content='a'></b>",
            ),
            // A subject that is compared but gives no statement.
            (
                format!("<p about='urn:{long}'>"),
                "<b property='unknown'></b>",
            ),
            // Relations that every child completes.
            (format!("<p rel='{}'>", "dc:x ".repeat(50_000)), nothing),
            (format!("<p rel='{unknown}'>"), nothing),
            (format!("<p rev='{unknown}'>"), nothing),
            (format!("<p rel='{lists}' inlist=''>"), nothing),
            // Namespaces around every XML literal.
            (
                format!(
                    "<p{}>",
                    (0..100).fold(String::new(), |mut all, index| {
                        write!(all, " xmlns:n{index}='urn:{}'", &long[..4_000]).unwrap();
                        all
                    })
                ),
                "<b property='unknown' datatype='rdf:XMLLiteral'></b>",
            ),
        ] {
            let document = format!("{OPEN}{open}{}", member.repeat(50_000));
            let failure = error(host, &document).await;
            assert!(
                matches!(
                    failure,
                    Error::ExpansionLimit { .. } | Error::ElementLimit { .. }
                ),
                "{host:?} {}: {failure}",
                &open[..15]
            );
        }
    }
}

#[tokio::test]
async fn copied_patterns_end_at_the_expansion_limit() {
    let long = "x".repeat(200_000);
    let link = "<i about='#t' property='rdfa:copy' href='#p'></i>";
    let long_pattern = format!(
        "<p resource='#p' typeof='rdfa:Pattern'><b property='dc:x' content='{long}'></b></p>"
    );
    // A chain of patterns without statements, followed from many places.
    let mut chain = String::new();
    for index in 0..2_000 {
        write!(
            chain,
            "<p resource='#p{index}' typeof='rdfa:Pattern'>\
             <i property='rdfa:copy' href='#p{}'></i></p>",
            index + 1
        )
        .unwrap();
    }
    for host in [Host::Html, Host::Xhtml] {
        for document in [
            format!("{OPEN}{long_pattern}{}</body></html>", link.repeat(20_000)),
            format!(
                "{OPEN}{chain}{}</body></html>",
                link.replace("#p", "#p0").repeat(5_000)
            ),
        ] {
            let failure = error(host, &document).await;
            assert!(matches!(failure, Error::ExpansionLimit { .. }), "{failure}");
        }
        // Patterns that copy one another end.
        let circle = format!(
            "{OPEN}<p resource='#p' typeof='rdfa:Pattern'><b property='dc:x' content='a'></b>\
             <i property='rdfa:copy' href='#p'></i></p>{link}</body></html>"
        );
        let (triples, end) = read(host, &circle, &config("untrusted")).await;
        assert!(end.is_none() && triples.len() == 1, "{triples:?}");
    }
}

#[tokio::test]
async fn xml_literals_have_a_limit() {
    let open = "<p property='dc:x' datatype='rdf:XMLLiteral'>";
    for host in Host::ALL {
        for content in ["a".repeat(1_100_000), "<i></i>".repeat(200_000)] {
            let failure = error(host, &format!("{OPEN}{open}{content}</p></body></html>")).await;
            assert!(
                matches!(failure, Error::XmlLiteral(_)),
                "{host:?}: {failure}"
            );
        }
        // Literals inside one another, each read again.
        let nested = format!(
            "{OPEN}{}{}{}",
            open.replace("<p", "<b").repeat(50),
            "a".repeat(100_000),
            "</b>".repeat(50)
        );
        let failure = error(host, &nested).await;
        assert!(matches!(failure, Error::ExpansionLimit { .. }), "{failure}");
    }
}
