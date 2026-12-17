use std::alloc::{GlobalAlloc, Layout, System};
use std::fmt;
use std::fs::File;
use std::hint::black_box;
use std::io::Write as _;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::corpus::Corpus;
use crate::subjects::Subject;

/// System allocator that tracks live and peak heap bytes.
pub struct PeakAllocator {
    live: AtomicUsize,
    peak: AtomicUsize,
}

impl PeakAllocator {
    /// An allocator with zeroed counters.
    pub const fn new() -> Self {
        Self {
            live: AtomicUsize::new(0),
            peak: AtomicUsize::new(0),
        }
    }

    fn reset_peak(&self) -> usize {
        let live = self.live.load(Ordering::SeqCst);
        self.peak.store(live, Ordering::SeqCst);
        live
    }

    fn peak(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }

    fn grow(&self, bytes: usize) {
        let live = self.live.fetch_add(bytes, Ordering::Relaxed) + bytes;
        self.peak.fetch_max(live, Ordering::Relaxed);
    }

    fn shrink(&self, bytes: usize) {
        self.live.fetch_sub(bytes, Ordering::Relaxed);
    }
}

// SAFETY: every call delegates to `System` with the caller's layout.
unsafe impl GlobalAlloc for PeakAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: forwarded unchanged.
        let pointer = unsafe { System.alloc(layout) };
        if !pointer.is_null() {
            self.grow(layout.size());
        }
        pointer
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        // SAFETY: forwarded unchanged.
        unsafe { System.dealloc(pointer, layout) };
        self.shrink(layout.size());
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        // SAFETY: forwarded unchanged.
        let moved = unsafe { System.realloc(pointer, layout, size) };
        if !moved.is_null() {
            if size > layout.size() {
                self.grow(size - layout.size());
            } else {
                self.shrink(layout.size() - size);
            }
        }
        moved
    }
}

/// Best-of-N time and the peak heap growth of one run.
pub struct Measurement {
    subject: Subject,
    operation: &'static str,
    best: Duration,
    peak_bytes: usize,
    bytes: usize,
    triples: usize,
}

impl Measurement {
    const RUNS: usize = 5;
    /// The column header matching [`Measurement`]'s `Display`.
    pub const HEADER: &str =
        "operation subject                  best ms     MiB/s   peak heap MiB   triples";

    /// Measures one subject on its corpus.
    pub fn take(allocator: &PeakAllocator, subject: Subject, corpus: &Corpus) -> Self {
        let base = allocator.reset_peak();
        let triples = black_box(subject.run(corpus));
        let peak_bytes = allocator.peak().saturating_sub(base);
        let best = (0..Self::RUNS)
            .map(|_| {
                let start = Instant::now();
                black_box(subject.run(corpus));
                start.elapsed()
            })
            .min()
            .unwrap_or_default();
        Self {
            subject,
            operation: corpus.host().operation(),
            best,
            peak_bytes,
            bytes: corpus.text().len(),
            triples,
        }
    }
}

impl fmt::Display for Measurement {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let seconds = self.best.as_secs_f64();
        write!(
            f,
            "{:<9} {:<22} {:>9.1} {:>9.1} {:>15.1} {:>9}",
            self.operation,
            self.subject.label(),
            seconds * 1e3,
            self.bytes as f64 / seconds / f64::from(1 << 20),
            self.peak_bytes as f64 / f64::from(1 << 20),
            self.triples,
        )
    }
}

/// The optional TSV named by `BENCH_RESULTS`.
pub struct ResultsFile {
    file: Option<File>,
}

impl ResultsFile {
    /// Opens the file named by `BENCH_RESULTS` and writes its header.
    pub fn from_env() -> Self {
        let file = std::env::var_os("BENCH_RESULTS").map(|path| {
            let mut file = File::create(path).expect("BENCH_RESULTS is writable");
            writeln!(file, "operation\tsubject\tside\tnanos\tpeak_bytes")
                .expect("BENCH_RESULTS is writable");
            file
        });
        Self { file }
    }

    /// Appends one measurement row.
    pub fn record(&mut self, measurement: &Measurement) {
        let Some(file) = &mut self.file else {
            return;
        };
        let side = if measurement.subject.is_ours() {
            "ours"
        } else {
            "competitor"
        };
        writeln!(
            file,
            "{}\t{}\t{side}\t{}\t{}",
            measurement.operation,
            measurement.subject.label(),
            measurement.best.as_nanos(),
            measurement.peak_bytes,
        )
        .expect("BENCH_RESULTS is writable");
    }
}
