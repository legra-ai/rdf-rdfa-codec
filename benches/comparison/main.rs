//! RDFa extraction throughput and peak heap use against the Rust crates that
//! extract RDFa: `oxixml-rdfa` (XML and HTML), `rudof_rdfa` (HTML) and
//! `graph-rdfa-processor` (HTML).
//!
//! Run with `cargo bench --bench rdfa_comparison`. `BENCH_RECORDS` sets the
//! size of the generated catalogue; without `--bench`, as under `cargo test`,
//! a small corpus runs as a smoke test. `BENCH_SUBJECT=<index>` runs only that
//! subject repeatedly, for a profiler. `BENCH_RESULTS=<path>` writes a TSV of
//! the measurements for `scripts/competitor_watch.py`.

mod corpus;
mod measure;
mod subjects;

use corpus::{Corpus, Host};
use measure::{Measurement, PeakAllocator, ResultsFile};
use subjects::Subject;

#[global_allocator]
static ALLOCATOR: PeakAllocator = PeakAllocator::new();

fn main() {
    let xml = Corpus::new(Host::Xml);
    let html = Corpus::new(Host::Html);
    let corpus_of = |subject: Subject| match subject.host() {
        Host::Xml => &xml,
        Host::Html => &html,
    };
    if let Some(subject) = Subject::from_env() {
        for _ in 0..10 {
            subject.run(corpus_of(subject));
        }
        return;
    }
    Subject::assert_equivalent(&xml, &html);
    let mut results = ResultsFile::from_env();
    println!("{}", Measurement::HEADER);
    for subject in Subject::ALL {
        let measurement = Measurement::take(&ALLOCATOR, subject, corpus_of(subject));
        println!("{measurement}");
        results.record(&measurement);
    }
}
