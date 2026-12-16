//! Compare XML+RDFa and HTML+RDFa extraction with the `oxixml-rdfa` crate.
//!
//! Both implementations process the same generated catalogue document. Before
//! the Criterion throughput runs, the harness prints the peak heap size each
//! implementation reaches while processing it once. `oxixml-rdfa` offers only
//! a blocking DOM API; the harness calls it inside the same Tokio runtime that
//! drives this crate's asynchronous reader.

use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt::Write as _;
use std::hint::black_box;
use std::num::NonZeroUsize;
use std::sync::atomic::{AtomicUsize, Ordering};

use criterion::{Criterion, Throughput, criterion_group, criterion_main};
use iri_rfc3987::Iri;
use oxixml_rdfa::{HostLanguage, RdfaParser};
use rdf_rdfa_codec::{ByteLimit, Config, HtmlReader, NodeLimit, XmlReader};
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
fn records(xml: &mut String, element: impl Fn(&str) -> &str) {
    for index in 0..RECORDS {
        let [
            product,
            name,
            sku,
            text,
            maker,
            offers,
            offer,
            price,
            currency,
        ] = [
            "product", "name", "sku", "text", "maker", "offers", "offer", "price", "currency",
        ]
        .map(&element);
        write!(
            xml,
            concat!(
                "  <{product} about=\"#product-{index}\" typeof=\"schema:Product\">\n",
                "    <{name} property=\"schema:name\" lang=\"en\" xml:lang=\"en\">",
                "Product number {index}</{name}>\n",
                "    <{name} property=\"schema:name\" lang=\"nl\" xml:lang=\"nl\">",
                "Product nummer {index}</{name}>\n",
                "    <{sku} property=\"schema:sku\">SKU-{index:08}</{sku}>\n",
                "    <{text} property=\"schema:description\">A durable item &amp; its ",
                "accessories, catalogued as entry {index}.</{text}>\n",
                "    <{maker} rel=\"schema:manufacturer\" resource=\"#maker-{maker_id}\"></{maker}>\n",
                "    <{offers} rel=\"schema:offers\">\n",
                "      <{offer} typeof=\"schema:Offer\">\n",
                "        <{price} property=\"schema:price\" datatype=\"xsd:decimal\" ",
                "content=\"{price_value}.99\">{price_value}.99 EUR</{price}>\n",
                "        <{currency} property=\"schema:priceCurrency\">EUR</{currency}>\n",
                "      </{offer}>\n",
                "    </{offers}>\n",
                "  </{product}>\n",
            ),
            product = product,
            name = name,
            sku = sku,
            text = text,
            maker = maker,
            offers = offers,
            offer = offer,
            price = price,
            currency = currency,
            index = index,
            maker_id = index % 97,
            price_value = index % 500,
        )
        .unwrap();
    }
}

fn xml_catalogue() -> Vec<u8> {
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n",
        "<catalogue prefix=\"schema: http://schema.org/ ",
        "xsd: http://www.w3.org/2001/XMLSchema#\">\n",
    ));
    records(&mut xml, |name| name);
    xml.push_str("</catalogue>\n");
    xml.into_bytes()
}

fn html_catalogue() -> Vec<u8> {
    let mut html = String::from(concat!(
        "<!DOCTYPE html>\n<html prefix=\"schema: http://schema.org/ ",
        "xsd: http://www.w3.org/2001/XMLSchema#\">\n<head><title>Catalogue</title></head>\n<body>\n",
    ));
    records(&mut html, |name| match name {
        "product" | "offers" | "offer" => "div",
        "text" => "p",
        "maker" => "link",
        _ => "span",
    });
    html.push_str("</body>\n</html>\n");
    html.into_bytes()
}

fn runtime() -> Runtime {
    Builder::new_current_thread().build().unwrap()
}

fn config(input: &[u8]) -> Config {
    let base = Iri::parse_owned(BASE.to_owned()).unwrap();
    Config::new(
        base.clone(),
        ByteLimit::new(NonZeroUsize::new(input.len()).unwrap()),
        NonZeroUsize::new(64).unwrap(),
    )
    .with_node_limit(NodeLimit::new(NonZeroUsize::new(input.len()).unwrap()))
    .with_blank_node_scope(base)
}

fn legra_xml(runtime: &Runtime, input: &[u8], config: &Config) -> usize {
    runtime.block_on(async {
        let mut reader = XmlReader::new(input, config);
        let mut count = 0_usize;
        while let Some(triple) = reader.next().await.unwrap() {
            black_box(triple);
            count += 1;
        }
        count
    })
}

fn legra_html(runtime: &Runtime, input: &[u8], config: &Config) -> usize {
    runtime.block_on(async {
        let mut reader = HtmlReader::new(input, config);
        let mut count = 0_usize;
        while let Some(triple) = reader.next().await.unwrap() {
            black_box(triple);
            count += 1;
        }
        count
    })
}

fn oxixml(runtime: &Runtime, input: &[u8], host: HostLanguage) -> usize {
    runtime.block_on(async {
        RdfaParser::new()
            .with_base_iri(BASE)
            .unwrap()
            .with_host_language(host)
            .for_slice(std::str::from_utf8(input).unwrap())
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

type LegraRead = fn(&Runtime, &[u8], &Config) -> usize;

fn compare(
    criterion: &mut Criterion,
    runtime: &Runtime,
    group: &str,
    input: &[u8],
    legra: LegraRead,
    host: HostLanguage,
) {
    let config = config(input);
    println!("{group} input: {} bytes", input.len());
    report_peak(&format!("{group}/rdf-rdfa-codec"), || {
        legra(runtime, input, &config)
    });
    report_peak(&format!("{group}/oxixml-rdfa"), || {
        oxixml(runtime, input, host)
    });
    assert_eq!(legra(runtime, input, &config), oxixml(runtime, input, host));

    let mut benchmarks = criterion.benchmark_group(group);
    benchmarks.throughput(Throughput::Bytes(input.len() as u64));
    benchmarks.sample_size(20);
    benchmarks.bench_function("rdf-rdfa-codec", |bench| {
        bench.iter(|| legra(runtime, input, &config));
    });
    benchmarks.bench_function("oxixml-rdfa", |bench| {
        bench.iter(|| oxixml(runtime, input, host));
    });
    benchmarks.finish();
}

fn comparison(criterion: &mut Criterion) {
    let runtime = runtime();
    compare(
        criterion,
        &runtime,
        "xml",
        &xml_catalogue(),
        legra_xml,
        HostLanguage::Xml,
    );
    compare(
        criterion,
        &runtime,
        "html",
        &html_catalogue(),
        legra_html,
        HostLanguage::Html5,
    );
}

criterion_group!(benches, comparison);
criterion_main!(benches);
