//! Futures dropped at every point where they can wait.

mod readers;

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use rdf_rdfa_codec::{Error, ReaderBuffers};
use rdf_structural_model::Triple;
use readers::pieces::Pieces;
use readers::{AnyReader, Host, config};

const DOCUMENT: &str = "<html xmlns=\"http://www.w3.org/1999/xhtml\"><head>\
    <base href=\"http://b/\"/><title property=\"dc:title\">é &amp; x</title></head>\
    <body><p about=\"s\" property=\"dc:title\" content=\"c\">t</p></body></html>";

/// Polls until the future has waited more than `waits` times, and drops it
/// then. Counts down the times it did wait.
fn poll_for<F: Future>(future: F, waits: &mut usize) -> Option<F::Output> {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        match future.as_mut().poll(&mut cx) {
            Poll::Ready(output) => return Some(output),
            Poll::Pending if *waits == 0 => return None,
            Poll::Pending => *waits -= 1,
        }
    }
}

fn reader(host: Host) -> AnyReader<Pieces<'static>> {
    let source = Pieces::new(DOCUMENT.as_bytes(), 1).waiting();
    AnyReader::with_buffers(host, source, &config("cancel"), ReaderBuffers::new())
}

/// Reads statements until the document ends or `waits` are used up. Returns
/// whether it ended.
fn read(
    reader: &mut AnyReader<Pieces<'static>>,
    triples: &mut Vec<Triple>,
    mut waits: usize,
) -> bool {
    loop {
        match poll_for(reader.next(), &mut waits) {
            Some(Ok(Some(triple))) => triples.push(triple),
            Some(Ok(None)) => return true,
            Some(Err(error)) => panic!("{error}"),
            None => return false,
        }
    }
}

#[test]
fn a_read_dropped_anywhere_is_reported_or_resumed() {
    for host in Host::ALL {
        let mut expected = Vec::new();
        assert!(read(&mut reader(host), &mut expected, usize::MAX));
        assert_eq!(expected.len(), 2, "{host:?}");
        for cut in 0.. {
            let mut reader = reader(host);
            let mut triples = Vec::new();
            if read(&mut reader, &mut triples, cut) {
                assert!(cut > DOCUMENT.len());
                break;
            }
            assert!(expected.starts_with(&triples), "{host:?}");
            if host == Host::Html {
                assert!(read(&mut reader, &mut triples, usize::MAX));
                assert_eq!(triples, expected);
                continue;
            }
            let mut next = || poll_for(reader.next(), &mut usize::MAX.clone()).unwrap();
            assert!(matches!(next(), Err(Error::Interrupted)), "{host:?}");
            assert!(matches!(next(), Err(Error::Failed)), "{host:?}");
            assert_eq!(reader.error_position(), None);
        }
    }
}

/// The HTML reader continues also when every single wait is dropped.
#[test]
fn an_html_read_dropped_every_time_still_ends() {
    let mut expected = Vec::new();
    assert!(read(&mut reader(Host::Html), &mut expected, usize::MAX));
    let mut reader = reader(Host::Html);
    let mut triples = Vec::new();
    while !read(&mut reader, &mut triples, 0) {}
    assert_eq!(triples, expected);
}
