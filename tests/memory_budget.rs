//! Reading under every memory budget: same statements, same promptness.

mod readers;

use std::pin::{Pin, pin};
use std::task::{Context, Poll, Waker};

use rdf_rdfa_codec::{Config, MemoryBudget, ReaderBuffers};
use readers::{AnyReader, Host, config};
use tokio::io::{AsyncRead, ReadBuf};

/// Budgets from the minimum to far beyond every document below.
fn budgets() -> impl Iterator<Item = MemoryBudget> {
    let minimum = Config::MINIMUM_MEMORY_BUDGET.bytes();
    [minimum, minimum + 1, 1024, 4096, 1 << 16, 1 << 20]
        .into_iter()
        .map(MemoryBudget::new)
        .chain([Config::DEFAULT_MEMORY_BUDGET])
}

fn budgeted(budget: MemoryBudget) -> Config {
    config("budget").with_memory_budget(budget).unwrap()
}

/// Delivers the released bytes, then stays pending; counts its polls.
struct Stalling<'a> {
    released: &'a [u8],
    polls: usize,
}

impl AsyncRead for &mut Stalling<'_> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        self.polls += 1;
        if self.released.is_empty() {
            return Poll::Pending;
        }
        let count = self.released.len().min(buffer.remaining());
        let (now, rest) = self.released.split_at(count);
        buffer.put_slice(now);
        self.released = rest;
        Poll::Ready(Ok(()))
    }
}

/// It names its encoding: an HTML page that does not has to wait for more.
const START: &str = concat!(
    r#"<html xmlns="http://www.w3.org/1999/xhtml">"#,
    r#"<head><meta charset="utf-8"/><title>t</title></head>"#,
    r#"<body><p about="urn:s" property="dc:title" content="a"></p>"#,
);
const NEXT: &str = r#"<p about="urn:s" property="dc:title">b</p>"#;

#[test]
fn a_statement_is_returned_once_its_bytes_have_arrived() {
    for host in Host::ALL {
        for budget in budgets() {
            // New buffers, then buffers whose input has grown to the budget.
            let mut buffers = ReaderBuffers::new();
            for _ in 0..2 {
                for (body, expected) in [("", 1), (NEXT, 2)] {
                    let document = format!("{START}{body}");
                    let mut source = Stalling {
                        released: document.as_bytes(),
                        polls: 0,
                    };
                    let mut reader =
                        AnyReader::with_buffers(host, &mut source, &budgeted(budget), buffers);
                    let mut cx = Context::from_waker(Waker::noop());
                    for _ in 0..expected {
                        let pull = pin!(reader.next()).poll(&mut cx);
                        assert!(
                            matches!(pull, Poll::Ready(Ok(Some(_)))),
                            "{host:?} {budget:?} withheld a statement that had arrived"
                        );
                    }
                    assert!(pin!(reader.next()).poll(&mut cx).is_pending());
                    buffers = reader.into_buffers();
                }
                let long = format!("{START}{}</body></html>", " ".repeat(1 << 21));
                let config = budgeted(budget);
                let mut reader = AnyReader::with_buffers(host, long.as_bytes(), &config, buffers);
                let mut cx = Context::from_waker(Waker::noop());
                while let Poll::Ready(Ok(Some(_))) = pin!(reader.next()).poll(&mut cx) {}
                buffers = reader.into_buffers();
            }
        }
    }
}

#[test]
fn the_source_is_read_only_while_polled() {
    for host in Host::ALL {
        for budget in budgets() {
            let mut source = Stalling {
                released: START.as_bytes(),
                polls: 0,
            };
            let mut reader =
                AnyReader::with_buffers(host, &mut source, &budgeted(budget), ReaderBuffers::new());
            drop(reader.next());
            let mut cx = Context::from_waker(Waker::noop());
            assert!(pin!(reader.next()).poll(&mut cx).is_ready());
            drop(reader);
            // The document fits in one read of any budget.
            assert_eq!(source.polls, 1, "{host:?} {budget:?}");
        }
    }
}

#[tokio::test]
async fn every_budget_reads_the_same_statements() {
    // Multi-byte text and tags longer than the small buffers, so that
    // characters and events straddle every read.
    let body: String = (0..60)
        .map(|index| {
            let long = "é€𝄞x".repeat(if index % 7 == 0 { 2000 } else { index });
            format!(r#"<p about="urn:s{index}" property="dc:title" title="{long}">{long}&amp;</p>"#)
        })
        .collect();
    let document = format!("{START}{body}</body></html>");
    for host in Host::ALL {
        let expected = AnyReader::read(host, document.as_bytes(), &config("budget")).await;
        assert_eq!(expected.triples.len(), 61, "{}", expected.end);
        assert_eq!(expected.end, "Ok(None)");
        for budget in budgets() {
            let reading = AnyReader::read(host, document.as_bytes(), &budgeted(budget)).await;
            assert_eq!(reading, expected, "{host:?} {budget:?}");
        }
    }
}

#[test]
fn a_budget_below_the_minimum_is_a_typed_error() {
    let budget = MemoryBudget::new(Config::MINIMUM_MEMORY_BUDGET.bytes() - 1);
    let error = config("budget").with_memory_budget(budget).unwrap_err();
    assert_eq!(error.requested(), budget);
    assert_eq!(error.minimum(), Config::MINIMUM_MEMORY_BUDGET);
}
