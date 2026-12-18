//! Single-threaded process so fault injection never affects the test runner.
use std::alloc::{GlobalAlloc, Layout, System};
use std::io::{self, BufRead};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};

pub use xp_core::*;
#[path = "../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
use opds::json::{FeedParser, PublicationParser, Resolver};
use opds::{Blocks, Consumer, Error};

#[global_allocator]
static HEAP: Probe = Probe;
struct Probe;
static ACTIVE: AtomicBool = AtomicBool::new(false);
static FAIL: AtomicUsize = AtomicUsize::new(0);
static CALLS: AtomicUsize = AtomicUsize::new(0);
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);
static LARGEST: AtomicUsize = AtomicUsize::new(0);

// SAFETY: Every successful allocation and its matching free use System.
// The default realloc also counts the overlap between old and new blocks.
unsafe impl GlobalAlloc for Probe {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ACTIVE.load(Relaxed) {
            if CALLS.fetch_add(1, Relaxed) + 1 == FAIL.load(Relaxed) {
                return std::ptr::null_mut();
            }
            let n = layout.size();
            PEAK.fetch_max(LIVE.fetch_add(n, Relaxed) + n, Relaxed);
            LARGEST.fetch_max(n, Relaxed);
        }
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if ACTIVE.load(Relaxed) {
            LIVE.fetch_sub(layout.size(), Relaxed);
        }
        System.dealloc(ptr, layout)
    }
}

fn check(mut parse: impl FnMut() -> Result<(), Error>) -> (usize, usize, usize) {
    let run = |fail, parse: &mut dyn FnMut() -> Result<(), Error>| {
        FAIL.store(fail, Relaxed);
        CALLS.store(0, Relaxed);
        PEAK.store(0, Relaxed);
        LARGEST.store(0, Relaxed);
        ACTIVE.store(true, Relaxed);
        let result = parse();
        ACTIVE.store(false, Relaxed);
        assert_eq!(LIVE.load(Relaxed), 0, "leak on allocation {fail}");
        result
    };
    assert_ne!(run(0, &mut parse), Err(Error::Allocation));
    let calls = CALLS.load(Relaxed);
    let peak = PEAK.load(Relaxed);
    let largest = LARGEST.load(Relaxed);
    for i in 1..=calls {
        assert_eq!(
            run(i, &mut parse),
            Err(Error::Allocation),
            "allocation {i}/{calls}"
        );
    }
    (calls, peak, largest)
}

fn blocks(n: usize) -> Blocks {
    Blocks {
        internal: 4096 + n * 228,
        psram: 0,
    }
}

fn main() {
    println!("case,sdk_feed_peak,arena_reserved,arena_used,rust_feed_peak,largest,detail_peak,resolver_peak,faults");
    for line in io::stdin().lock().lines() {
        let line = line.unwrap();
        let mut fields = line.split(' ');
        let name = fields.next().unwrap();
        let n = fields.next().unwrap().parse().unwrap();
        let facets: fn() -> Blocks = match fields.next().unwrap() {
            "0" => || blocks(0),
            "3" => || blocks(3),
            "24" => || blocks(24),
            _ => panic!("unknown facet capacity"),
        };
        let lang = match fields.next().unwrap() {
            "-" => &[][..],
            lang => lang.as_bytes(),
        };
        let hex = fields.next().unwrap();
        let input: Vec<_> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        let sdk = fields.nth(1).unwrap();
        let mut faults = 0;
        let mut measurements = None;
        for chunk in [1, 7, 31, 1024, 2048, 1 << 30] {
            let (f, peak, largest) = if n < 8 {
                (0, 0, 0)
            } else {
                check(|| {
                    let mut parser = FeedParser::new(blocks(n), facets, lang)?;
                    for bytes in input.chunks(chunk) {
                        parser.write(bytes)?;
                    }
                    parser.finish()
                })
            };
            let (d, detail, _) = check(|| {
                let mut parser = PublicationParser::new(lang);
                for bytes in input.chunks(chunk) {
                    parser.write(bytes)?;
                }
                parser.finish()
            });
            let (r, resolve, _) = check(|| {
                let mut parser = Resolver::default();
                for bytes in input.chunks(chunk) {
                    parser.write(bytes)?;
                }
                parser.finish().map(|_| ())
            });
            faults += f + d + r;
            let current = (peak, largest, detail, resolve);
            assert_eq!(*measurements.get_or_insert(current), current);
        }
        let (reserved, used) = match FeedParser::new(blocks(n), facets, lang) {
            Ok(mut parser) => {
                let _ = parser.write(&input);
                let _ = parser.finish();
                opds::json::arena_usage(parser.feed())
            }
            Err(Error::Allocation) if n < 8 => (0, 0),
            Err(_) => panic!("unexpected reservation error"),
        };
        let (peak, largest, detail, resolve) = measurements.unwrap();
        println!("{name},{sdk},{reserved},{used},{peak},{largest},{detail},{resolve},{faults}");
    }
}
