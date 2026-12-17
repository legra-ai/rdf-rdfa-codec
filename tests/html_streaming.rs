//! Streaming behaviour and element-stack rules of the HTML+RDFa reader.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io;
use std::num::NonZeroUsize;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};

use iri_rfc3987::Iri;
use rdf_rdfa_codec::{ByteLimit, Config, HtmlReader};
use rdf_structural_model::{Literal, Subject, Term, Triple};
use tokio::io::{AsyncRead, ReadBuf};

const DOC: &str = "https://example.org/doc";

/// Tracks the live and peak heap of this test binary.
struct PeakAllocator {
    live: AtomicUsize,
    peak: AtomicUsize,
}

impl PeakAllocator {
    fn reset(&self) -> usize {
        let live = self.live.load(Ordering::SeqCst);
        self.peak.store(live, Ordering::SeqCst);
        live
    }

    fn peak_since(&self, baseline: usize) -> usize {
        self.peak.load(Ordering::SeqCst).saturating_sub(baseline)
    }
}

// SAFETY: delegates to the system allocator and only counts bytes.
unsafe impl GlobalAlloc for PeakAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: the caller upholds the layout contract.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            let live = self.live.fetch_add(layout.size(), Ordering::SeqCst) + layout.size();
            self.peak.fetch_max(live, Ordering::SeqCst);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: the pointer came from `alloc` with this layout.
        unsafe { System.dealloc(pointer, layout) };
        self.live.fetch_sub(layout.size(), Ordering::SeqCst);
    }
}

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator {
    live: AtomicUsize::new(0),
    peak: AtomicUsize::new(0),
};

/// An HTML document of `records` repeated records, generated while read.
struct Generated {
    // bounded: the head, one record or the tail.
    pending: Vec<u8>,
    offset: usize,
    remaining: usize,
    tail: bool,
}

impl Generated {
    const RECORD: &str = "<div typeof=\"Product\"><span property=\"name\">Lamp &amp; shade</span>\
        <p>Free text <b>with <i>markup</i></b><li>one<li>two<br><img src=\"x.png\"></p></div>\n";

    fn new(records: usize) -> Self {
        Self {
            pending: b"<!DOCTYPE html><html><head><title>T</title></head>\
                <body vocab=\"http://schema.org/\">"
                .to_vec(),
            offset: 0,
            remaining: records,
            tail: false,
        }
    }
}

impl AsyncRead for Generated {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        if this.offset == this.pending.len() {
            this.offset = 0;
            this.pending.clear();
            if this.remaining > 0 {
                this.remaining -= 1;
                this.pending.extend_from_slice(Self::RECORD.as_bytes());
            } else if !this.tail {
                this.tail = true;
                this.pending.extend_from_slice(b"</body></html>");
            }
        }
        let count = (this.pending.len() - this.offset).min(buffer.remaining());
        buffer.put_slice(&this.pending[this.offset..this.offset + count]);
        this.offset += count;
        Poll::Ready(Ok(()))
    }
}

fn config(bytes: usize) -> Config {
    Config::new(
        Iri::parse_owned(DOC.to_owned()).unwrap(),
        ByteLimit::new(NonZeroUsize::new(bytes).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(Iri::parse_owned(DOC.to_owned()).unwrap())
}

async fn html(document: &str) -> Vec<Triple> {
    let mut reader = HtmlReader::new(document.as_bytes(), &config(1 << 20));
    let mut triples = Vec::new();
    while let Some(triple) = reader.next().await.unwrap() {
        triples.push(triple);
    }
    triples
}

/// The peak heap and statement count of reading `records` records.
async fn peak(records: usize) -> (usize, usize) {
    let options = config(usize::MAX);
    let baseline = ALLOCATOR.reset();
    let mut reader = HtmlReader::new(Generated::new(records), &options);
    let mut count = 0;
    while reader.next().await.unwrap().is_some() {
        count += 1;
    }
    drop(reader);
    (ALLOCATOR.peak_since(baseline), count)
}

#[tokio::test(flavor = "current_thread")]
async fn peak_memory_does_not_grow_with_the_document() {
    let (small, small_count) = peak(100).await;
    let (large, large_count) = peak(20_000).await;
    // Two statements per record and one rdfa:usesVocabulary.
    assert_eq!(small_count, 201);
    assert_eq!(large_count, 40_001);
    // The large document is 200 times longer: about 3 MB.
    assert!(large < 256 * 1024, "peak {large} bytes");
    assert!(large <= small + 4096, "peak {large} bytes, small {small}");
}

#[tokio::test]
async fn the_first_statement_needs_only_the_first_slice() {
    let mut document = br#"<p about="urn:s" property="dc:title">T</p>"#.to_vec();
    document.resize(40_000, b' ');
    let mut source = document.as_slice();
    let options = config(64_000);
    let mut reader = HtmlReader::new(&mut source, &options);
    assert!(reader.next().await.unwrap().is_some());
    drop(reader);
    assert_eq!(document.len() - source.len(), 8192);
}

#[tokio::test]
async fn implied_end_tags_close_paragraphs_and_list_items() {
    let triples = html(
        r#"<body prefix="ex: urn:ex:"><p about="urn:p" property="ex:a">one<div property="ex:b">two</div>
        <ul about="urn:list"><li property="ex:c">x<li property="ex:c">y</ul>"#,
    )
    .await;
    let mut values: Vec<_> = triples
        .iter()
        .map(|triple| (triple.subject().clone(), triple.object().clone()))
        .collect();
    values.sort_by_key(|(_, object)| format!("{object:?}"));
    let p = Subject::Iri(Iri::parse_owned("urn:p".to_owned()).unwrap());
    let list = Subject::Iri(Iri::parse_owned("urn:list".to_owned()).unwrap());
    let doc = Subject::Iri(Iri::parse_owned(DOC.to_owned()).unwrap());
    let literal = |value: &str| Term::Literal(Literal::string(value));
    assert_eq!(
        values,
        [
            (p, literal("one")),
            (doc, literal("two")),
            (list.clone(), literal("x")),
            (list, literal("y")),
        ]
    );
}

#[tokio::test]
async fn raw_text_is_not_markup() {
    let triples = html(
        r#"<script property="dc:title">if (a < b) { x = '<span about="urn:no">'; }</script><style about="urn:no"></style>"#,
    )
    .await;
    assert_eq!(triples.len(), 1, "{triples:?}");
    assert_eq!(
        triples[0].object(),
        &Term::Literal(Literal::string(
            r#"if (a < b) { x = '<span about="urn:no">'; }"#
        ))
    );
}

#[tokio::test]
async fn late_html_and_body_attributes_are_ignored() {
    let triples = html(
        r#"<p>text</p><body typeof="foaf:Page"><html about="urn:late" property="dc:title" content="t">"#,
    )
    .await;
    assert!(triples.is_empty(), "{triples:?}");
}

#[tokio::test]
async fn base_is_honoured_only_before_the_body() {
    let triples =
        html(r#"<p about="a" property="dc:title">t</p><base href="https://example.com/">"#).await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("https://example.org/a".to_owned()).unwrap())
    );
    let triples =
        html(r#"<html><base href="https://example.com/"><p about="a" property="dc:title">t</p>"#)
            .await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("https://example.com/a".to_owned()).unwrap())
    );
}

#[tokio::test]
async fn character_references_are_decoded() {
    let triples =
        html(r#"<p property="dc:title" about="urn:a&amp;b">&lt;&#x41;&eacute;&gt;</p>"#).await;
    assert_eq!(
        triples[0].subject(),
        &Subject::Iri(Iri::parse_owned("urn:a&b".to_owned()).unwrap())
    );
    assert_eq!(triples[0].object(), &Term::Literal(Literal::string("<Aé>")));
}
