//! The first bytes of an HTML page, which can name its encoding.

mod html_pages;
mod readers;

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use html_pages::{Page, encode, given, page, utf16};
use rdf_rdfa_codec::{Error, HtmlReader};
use readers::pieces::Pieces;
use readers::{config, limited};
use tokio::io::{AsyncRead, ReadBuf};

/// The first 1,024 bytes count, and a tag that they have only a part of does
/// not.
#[tokio::test]
async fn only_the_start_of_the_page_is_looked_at() {
    let meta = "<meta charset=windows-1252>";
    for (end, counts) in [(1023, true), (1024, true), (1025, false), (3000, false)] {
        let before = "<!DOCTYPE html>".len() + meta.len() + "<i>".len();
        let head = format!("<i>{}{meta}", " ".repeat(end - before));
        let html = page(&head, "\u{E9}");
        assert_eq!(html.find(meta).unwrap() + meta.len(), end);
        if counts {
            let page = Page::read(&encode("windows-1252", &html), &config("e")).await;
            page.check("\u{E9}", "windows-1252", Some("windows-1252"));
        } else {
            let page = Page::read(html.as_bytes(), &config("e")).await;
            page.check("\u{E9}", "UTF-8", None);
        }
        // With a caller the same bytes count.
        let page = Page::read(html.as_bytes(), &given("utf-8")).await;
        page.check("\u{E9}", "UTF-8", counts.then_some("windows-1252"));
    }
}

/// The limit counts the bytes of the page, and can cut a character.
#[tokio::test]
async fn the_limit_counts_the_page() {
    let html = page("<meta charset=shift_jis>", &"日本".repeat(900));
    for (bytes, limits) in [
        (html.clone().into_bytes(), [1, 500, 1023, 1024, 1025, 3001]),
        (encode("shift_jis", &html), [1, 500, 1023, 1024, 1025, 3000]),
        (
            utf16(&format!("\u{FEFF}{html}"), u16::to_le_bytes),
            [1, 501, 1023, 1024, 1025, 3001],
        ),
    ] {
        let config = if bytes == html.as_bytes() {
            given("utf-8")
        } else {
            config("e")
        };
        let encoding = config.clone();
        assert_eq!(Page::read(&bytes, &encoding).await.failure, None);
        for limit in limits {
            let mut config = limited("e", limit);
            if bytes == html.as_bytes() {
                config = config.with_encoding("utf-8".parse().unwrap());
            }
            let failure = Page::read(&bytes, &config).await.failure.unwrap();
            assert_eq!(failure.0, format!("{:?}", Error::InputLimit { limit }));
        }
        let config = limited("e", bytes.len());
        let config = if bytes == html.as_bytes() {
            config.with_encoding("utf-8".parse().unwrap())
        } else {
            config
        };
        assert_eq!(Page::read(&bytes, &config).await.failure, None);
    }
}

/// A source that gives one part of a page and then nothing more.
struct Stalled<'a>(&'a [u8]);

impl AsyncRead for Stalled<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.0.is_empty() {
            return Poll::Pending;
        }
        let (now, later) = self.0.split_at(self.0.len().min(buffer.remaining()));
        buffer.put_slice(now);
        self.0 = later;
        Poll::Ready(Ok(()))
    }
}

/// A page waits for no more bytes than it needs to know its encoding.
#[test]
fn a_part_of_a_page_gives_its_statements() {
    let named = page("<meta charset=windows-1252>", "a");
    let unnamed = page("", "a");
    for (part, config, gives) in [
        (named.clone(), config("e"), true),
        (unnamed.clone(), config("e"), false),
        (unnamed.clone(), given("utf-8"), true),
        (unnamed.clone(), given("koi8-r"), true),
        (format!("\u{FEFF}{unnamed}"), config("e"), true),
        (format!("{unnamed}{}", " ".repeat(1024)), config("e"), true),
    ] {
        assert!(!gives || part.len() < 1200);
        let mut reader = HtmlReader::new(Stalled(part.as_bytes()), &config);
        let next = std::pin::pin!(reader.next()).poll(&mut Context::from_waker(Waker::noop()));
        match next {
            Poll::Ready(Ok(Some(_))) => assert!(gives, "{part}"),
            Poll::Pending => assert!(!gives, "{part}"),
            other => panic!("{other:?}"),
        }
    }
}

/// The text before a failure of the source is read, also when it is short.
#[tokio::test]
async fn a_source_that_fails_says_nothing_about_the_page() {
    let start = page("", "a");
    for bytes in [
        start.clone().into_bytes(),
        [start.as_bytes(), b"\xE4\xB8"].concat(),
    ] {
        for piece in [1, usize::MAX] {
            let source = Pieces::new(&bytes, piece).failing();
            let mut reader = HtmlReader::new(source, &config("e"));
            assert!(matches!(reader.next().await, Ok(Some(_))));
            assert!(matches!(reader.next().await, Err(Error::Io(_))));
            assert_eq!(reader.error_position(), None);
        }
    }
}
