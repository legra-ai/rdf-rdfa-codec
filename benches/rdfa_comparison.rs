//! Compare XML+RDFa extraction with the `oxixml-rdfa` crate.
//!
//! Both implementations process the same generated catalogue document. Before
//! the Criterion throughput runs, the harness prints the peak heap size each
//! implementation reaches while processing it once. `oxixml-rdfa` offers only
//! a blocking DOM API; the harness calls it inside the same Tokio runtime that
//! drives this crate's asynchronous reader.

use std::alloc::{GlobalAlloc, Layout, System};
use std::convert::Infallible;
use std::fmt::Write as _;
use std::hint::black_box;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use iri_rfc3987::Iri;
use oxixml_rdfa::{HostLanguage, RdfaParser};
use rdf_rdfa_codec::{Config, read_xml};
use tokio::runtime::{Builder, Runtime};

const BASE: &str = "https://example.org/catalogue";
const RECORDS: usize = 10_000;

/// Tracks live and peak heap bytes for the whole benchmark process.
struct PeakAllocator {
    live: AtomicUsize,
    peak: AtomicUsize,
}

impl PeakAllocator {
    fn reset(&self) -> usize {
        let live = self.live.load(Ordering::Relaxed);
        self.peak.store(live, Ordering::Relaxed);
        live
    }

    fn peak_since(&self, baseline: usize) -> usize {
        self.peak.load(Ordering::Relaxed).saturating_sub(baseline)
    }
}

// SAFETY: every call delegates to `System`; the counters do not affect layout.
unsafe impl GlobalAlloc for PeakAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded unchanged to the system allocator.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            let live = self.live.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            self.peak.fetch_max(live, Ordering::Relaxed);
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged to the system allocator.
        unsafe { System.dealloc(pointer, layout) };
        self.live.fetch_sub(layout.size(), Ordering::Relaxed);
    }
}

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator {
    live: AtomicUsize::new(0),
    peak: AtomicUsize::new(0),
};

/// A product catalogue with typed resources, language-tagged and datatyped
/// literals, resource relations and a chained anonymous offer.
fn catalogue() -> Vec<u8> {
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<catalogue prefix=\"schema: http://schema.org/ ",
        "xsd: http://www.w3.org/2001/XMLSchema#\">\n",
    ));
    for index in 0..RECORDS {
        write!(
            xml,
            concat!(
                "  <product about=\"#product-{index}\" typeof=\"schema:Product\">\n",
                "    <name property=\"schema:name\" xml:lang=\"en\">Product number {index}</name>\n",
                "    <name property=\"schema:name\" xml:lang=\"nl\">Product nummer {index}</name>\n",
                "    <sku property=\"schema:sku\">SKU-{index:08}</sku>\n",
                "    <text property=\"schema:description\">A durable item &amp; its ",
                "accessories, catalogued as entry {index}.</text>\n",
                "    <maker rel=\"schema:manufacturer\" resource=\"#maker-{maker}\"/>\n",
                "    <offers rel=\"schema:offers\">\n",
                "      <offer typeof=\"schema:Offer\">\n",
                "        <price property=\"schema:price\" datatype=\"xsd:decimal\" ",
                "content=\"{price}.99\">{price}.99 EUR</price>\n",
                "        <currency property=\"schema:priceCurrency\">EUR</currency>\n",
                "      </offer>\n",
                "    </offers>\n",
                "  </product>\n",
            ),
            index = index,
            maker = index % 97,
            price = index % 500,
        )
        .unwrap();
    }
    xml.push_str("</catalogue>\n");
    xml.into_bytes()
}

fn runtime() -> Runtime {
    Builder::new_current_thread().build().unwrap()
}

fn config(input: &[u8]) -> Config {
    let base = Iri::parse_owned(BASE.to_owned()).unwrap();
    Config::new(
        base.clone(),
        NonZeroUsize::new(input.len()).unwrap(),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_blank_node_scope(base)
}

fn legra_read(runtime: &Runtime, input: &[u8], config: &Config) -> usize {
    runtime.block_on(async {
        let mut count = 0_usize;
        read_xml(input, config, async |triple| {
            black_box(triple);
            count += 1;
            Ok::<_, Infallible>(())
        })
        .await
        .unwrap();
        count
    })
}

fn oxixml_read(runtime: &Runtime, input: &str) -> usize {
    runtime.block_on(async {
        RdfaParser::new()
            .with_base_iri(BASE)
            .unwrap()
            .with_host_language(HostLanguage::Xml)
            .for_slice(input)
            .fold(0, |count, triple| {
                black_box(triple.unwrap());
                count + 1
            })
    })
}

fn report_peak(name: &str, run: impl FnOnce() -> usize) {
    let baseline = ALLOCATOR.reset();
    let items = black_box(run());
    let peak = ALLOCATOR.peak_since(baseline);
    println!("peak-heap {name}: {peak} bytes ({items} triples)");
}

fn comparison(criterion: &mut Criterion) {
    let input = catalogue();
    let text = std::str::from_utf8(&input).unwrap();
    let config = config(&input);
    let runtime = runtime();
    println!("input: {} bytes", input.len());
    report_peak("read/rdf-rdfa-codec", || {
        legra_read(&runtime, &input, &config)
    });
    report_peak("read/oxixml-rdfa", || oxixml_read(&runtime, text));
    assert_eq!(
        legra_read(&runtime, &input, &config),
        oxixml_read(&runtime, text)
    );

    let mut read = criterion.benchmark_group("read");
    read.throughput(Throughput::Bytes(input.len() as u64));
    read.sample_size(20);
    read.bench_function("rdf-rdfa-codec", |bench| {
        bench.iter(|| legra_read(&runtime, &input, &config));
    });
    read.bench_function("oxixml-rdfa", |bench| {
        bench.iter(|| oxixml_read(&runtime, text));
    });
    read.finish();
}

criterion_group!(benches, comparison);
criterion_main!(benches);
