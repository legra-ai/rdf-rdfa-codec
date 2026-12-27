//! What a DOCTYPE may hold, as XML 1.0 says, without fetching anything.

mod readers;

use std::cell::Cell;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use rdf_rdfa_codec::Error;
use rdf_structural_model::{Term, Triple};
use readers::pieces::Pieces;
use readers::{AnyReader, Host, config};
use tokio::io::{AsyncRead, ReadBuf};

const XHTML: &str = "http://www.w3.org/1999/xhtml";

/// The statements of `document` in every host language that is XML.
async fn read(document: &str) -> Result<Vec<Triple>, Error> {
    let mut seen: Vec<Result<Vec<Triple>, Error>> = Vec::new();
    for host in [Host::Xml, Host::Xhtml, Host::Xhtml1] {
        for piece in [1, usize::MAX] {
            let source = Pieces::new(document.as_bytes(), piece);
            let (triples, failure) = AnyReader::outcome(host, source, &config("e")).await;
            seen.push(match failure {
                None => Ok(triples),
                Some((error, at)) => {
                    assert!(at.is_some());
                    Err(error)
                }
            });
        }
    }
    let first = format!("{:?}", seen[0]);
    for result in &seen {
        assert_eq!(format!("{result:?}"), first, "{document}");
    }
    seen.remove(0)
}

/// A document whose DOCTYPE is `doctype`, with `body` in its body.
fn document(doctype: &str, body: &str) -> String {
    format!(
        "{doctype}<html xmlns=\"{XHTML}\" prefix=\"e: http://e.org/\"><head/><body>{body}</body></html>"
    )
}

/// The objects of a document with `subset` in its DOCTYPE.
async fn objects(subset: &str, body: &str) -> Result<Vec<String>, Error> {
    let triples = read(&document(&format!("<!DOCTYPE html [{subset}]>"), body)).await?;
    let object = |triple: &Triple| match triple.object() {
        Term::Literal(literal) => literal.lexical().to_owned(),
        Term::Iri(iri) => iri.as_str().to_owned(),
        other => panic!("{other:?}"),
    };
    Ok(triples.iter().map(object).collect())
}

/// The value of one property with the text `content`.
async fn text(subset: &str, content: &str) -> Result<String, Error> {
    let body = format!("<p property=\"e:p\">{content}</p>");
    Ok(objects(subset, &body).await?.remove(0))
}

#[tokio::test]
async fn entities_stand_for_their_text() {
    let subset = "<!-- ]> <!ENTITY a 'no'> --><?p ]> ?><!ELEMENT html ANY>\
        <!ENTITY a '1&b;&#38;#60;'><!ENTITY b '&amp;2'><!ENTITY a '<x/>'>\
        <!ENTITY lt '&#38;#60;'>";
    assert_eq!(text(subset, "&a;&lt;&#65;").await.unwrap(), "1&2<<A");
    let body = "<p property='e:p' content='\"&a;\t&quot;&#10;'/><a rel='e:&b;' href='&b;'/>";
    let subset = format!("{subset}<!ENTITY b 'no'>");
    let seen = objects(&subset, body).await.unwrap();
    assert_eq!(seen[0], "\"1&2< \"\n");
}

/// The canonicalizer knows none of the entities of the document. White space
/// of an entity in an attribute is a space.
#[tokio::test]
async fn an_xml_literal_has_the_text_of_its_entities() {
    let subset = "<!ENTITY a '&#38;#60;&#38;#38;é&#13;'><!ENTITY n 'urn:n'>\
        <!ATTLIST b title CDATA '&a;'>";
    let body = "<p property='e:p' datatype='rdf:XMLLiteral'>&a;<b xmlns='&n;'>&#38;</b></p>";
    assert_eq!(
        objects(subset, body).await.unwrap(),
        ["&lt;&amp;é&#xD;<b xmlns=\"urn:n\" title=\"&lt;&amp;é \">&amp;</b>"]
    );
}

#[tokio::test]
async fn attributes_have_the_defaults_of_the_document() {
    let subset = "<!ATTLIST p property NMTOKENS '  e:p  e:q ' content CDATA 'v'>\
        <!ATTLIST b xmlns CDATA 'urn:other' xmlns:x CDATA 'urn:x#' property CDATA 'x:p' \
         content CDATA #FIXED 'w'>";
    assert_eq!(
        objects(subset, "<p/><p content='u'></p><b/>")
            .await
            .unwrap(),
        ["v", "v", "u", "u", "w"]
    );
}

/// The base is read ahead, with the same declarations.
#[tokio::test]
async fn the_base_may_need_the_declarations() {
    for (subset, base) in [
        ("<!ENTITY h 'http://b.org'>", "<base href='&h;/x/y'/>"),
        ("<!ATTLIST base href CDATA 'http://b.org/x/y'>", "<base/>"),
    ] {
        let document = format!(
            "<!DOCTYPE html [{subset}]><html xmlns='{XHTML}'><head>{base}</head>\
             <body><p property='rdfs:seeAlso' resource='z'/></body></html>"
        );
        for host in [Host::Xhtml, Host::Xhtml1] {
            let source = Pieces::new(document.as_bytes(), 7);
            let (triples, failure) = AnyReader::outcome(host, source, &config("e")).await;
            assert!(failure.is_none(), "{failure:?}");
            let Term::Iri(object) = triples[0].object() else {
                panic!("{triples:?}");
            };
            assert_eq!(object.as_str(), "http://b.org/x/z");
        }
    }
}

#[tokio::test]
async fn an_entity_that_cannot_be_used_is_refused_where_it_is_used() {
    let subset = "<!ENTITY m '<b/>'><!ENTITY e SYSTEM 'file:///etc/passwd'><!ENTITY f '&e;'>";
    assert_eq!(text(subset, "x").await.unwrap(), "x");
    assert!(matches!(
        text(subset, "&m;").await,
        Err(Error::Unsupported(_))
    ));
    for used in ["&e;", "&f;", "<b title='&f;'/>"] {
        let result = text(subset, used).await;
        assert!(
            matches!(&result, Err(Error::ExternalEntity { name }) if name == "e"),
            "{used}: {result:?}"
        );
    }
    for unknown in ["&other;", "<b title='&other;'/>"] {
        let result = text(subset, unknown).await;
        assert!(matches!(result, Err(Error::Syntax(_))), "{result:?}");
    }
}

#[tokio::test]
async fn an_external_dtd_is_passed_and_never_fetched() {
    let doctype = "<!DOCTYPE html PUBLIC \"-//W3C//DTD XHTML+RDFa 1.1//EN\" \
        \"http://www.w3.org/MarkUp/DTD/xhtml-rdfa-2.dtd\">";
    let body = "<p property='e:p'>x&amp;y</p>";
    assert_eq!(read(&document(doctype, body)).await.unwrap().len(), 1);
    for unknown in ["&nbsp;", "<b title='&nbsp;'/>"] {
        let error = read(&document(doctype, unknown)).await.unwrap_err();
        assert!(matches!(error, Error::ExternalSubset), "{error:?}");
    }
}

#[tokio::test]
async fn a_doctype_stands_once_before_the_root() {
    for wrong in [
        "<!DOCTYPE r><!DOCTYPE r><r/>",
        "<r/><!DOCTYPE r>",
        "<r><!DOCTYPE r></r>",
        "<!DOCTYPE r [<!ENTITY a>]><r/>",
        "<!DOCTYPE r [<!ENTITY a '&a;'>]><r>&a;</r>",
    ] {
        let error = read(wrong).await.unwrap_err();
        assert!(
            matches!(error, Error::Syntax(_) | Error::Xml(_)),
            "{wrong}: {error:?}"
        );
    }
}

#[tokio::test]
async fn a_small_document_cannot_become_a_huge_one() {
    let mut subset = "<!ENTITY a0 'xxxxxxxxxxxxxxxx'>".to_owned();
    for level in 1..12 {
        let reference = format!("&a{};", level - 1).repeat(10);
        subset.push_str(&format!("<!ENTITY a{level} '{reference}'>"));
    }
    for body in ["&a11;", "<b title='&a11;'/>"] {
        let error = text(&subset, body).await.unwrap_err();
        assert!(
            matches!(
                error,
                Error::ExpansionLimit { .. } | Error::EntityDepthLimit { .. }
            ),
            "{error:?}"
        );
    }
    let subset = format!("<!ENTITY a '{}'>", "x".repeat(1 << 16));
    let body = "<b/>&a;".repeat(400);
    let error = text(&subset, &body).await.unwrap_err();
    assert!(matches!(error, Error::ExpansionLimit { .. }), "{error:?}");
}

/// Counts the bytes that are read from a document, at most 1 KiB at a time.
struct Counted<'a> {
    pieces: Pieces<'a>,
    read: &'a Cell<usize>,
}

impl AsyncRead for Counted<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let poll = Pin::new(&mut self.pieces).poll_read(cx, buffer);
        self.read
            .set(self.read.get() + buffer.filled().len() - before);
        poll
    }
}

/// The head is read ahead, and each of its tags is short. All of them together
/// may not expand to more than the document may.
#[tokio::test]
async fn the_head_cannot_become_huge_either() {
    const TEXT: usize = 1 << 16;
    const TAGS: usize = 1500;
    let text = "x".repeat(TEXT);
    for (subset, tag) in [
        (format!("<!ENTITY e '{text}'>"), "<meta content='&e;'/>"),
        (
            format!("<!ATTLIST m c CDATA '{text}'>"),
            "<m a='12345678901'/>",
        ),
    ] {
        let start = format!("<!DOCTYPE html [{subset}]><html xmlns='{XHTML}'><head>");
        let tags = tag.repeat(TAGS);
        let document = format!("{start}{tags}<base href='http://b.org/'/></head></html>");
        for host in [Host::Xhtml, Host::Xhtml1] {
            let read = Cell::new(0);
            let source = Counted {
                pieces: Pieces::new(document.as_bytes(), 1024),
                read: &read,
            };
            let (_, failure) = AnyReader::outcome(host, source, &config("e")).await;
            let Some((Error::ExpansionLimit { limit }, Some(at))) = failure else {
                panic!("{host:?} {tag}: {failure:?}");
            };
            // Every tag that was read had to be expanded.
            let expanded = (read.get() - start.len()) / tag.len() * TEXT;
            assert!(
                expanded as u64 <= 2 * limit,
                "{host:?} {tag}: {expanded} bytes, though {limit} are allowed"
            );
            let place = usize::try_from(at.byte_offset()).unwrap();
            assert_eq!((place - start.len()) % tag.len(), 0, "{host:?} {tag}");
            assert!(place < read.get(), "{host:?} {tag}");
        }
    }
}
