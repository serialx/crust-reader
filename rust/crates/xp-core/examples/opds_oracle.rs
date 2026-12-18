//! Host driver for test/expat_compat. No OPDS parser is linked into xp-core
//! in a normal build yet. The XML core is the regular library dependency.
#[path = "../src/opds/mod.rs"]
#[allow(dead_code)]
mod opds;
use opds::{atom::Atom, search, Blocks, Consumer, Entry, Error, Feed, Format, Kind, Sniffer};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use xp_core::{json, xml};

struct Faults;
static ATTEMPTS: AtomicUsize = AtomicUsize::new(0);
static DENY: AtomicUsize = AtomicUsize::new(usize::MAX);

#[global_allocator]
static ALLOC: Faults = Faults;
unsafe impl GlobalAlloc for Faults {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if ATTEMPTS.fetch_add(1, Relaxed) == DENY.load(Relaxed) {
            return std::ptr::null_mut();
        }
        System.alloc(layout)
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }
}

// Exercise every actual allocation in one successful run, including those
// inside the XML parser. Never inject during output, assertion or file I/O.
fn faults(mut run: impl FnMut() -> Result<(), Error>) {
    ATTEMPTS.store(0, Relaxed);
    run().unwrap();
    let count = ATTEMPTS.load(Relaxed);
    assert!(count > 0);
    for n in 0..count {
        ATTEMPTS.store(0, Relaxed);
        DENY.store(n, Relaxed);
        let result = run();
        DENY.store(usize::MAX, Relaxed);
        assert_eq!(result, Err(Error::Allocation), "allocation {n} of {count}");
    }
    println!("{count}");
}

fn value(s: &[u8]) {
    for b in s {
        print!("{b:02x}");
    }
    println!();
}
fn entries(feed: &Feed, rows: &[Entry]) {
    println!("{}", rows.len());
    for e in rows {
        println!(
            "{} {} {} {}",
            (e.kind == Kind::Book) as u8,
            e.purchase as u8,
            e.indirect as u8,
            e.lcp_license as u8
        );
        for span in [
            e.title,
            e.author,
            e.href,
            e.id,
            e.heading,
            e.detail,
            e.self_href,
            e.description,
            e.cover_href,
        ] {
            value(feed.arena.get(span));
        }
    }
}

fn report(feed: &Feed, failed: bool, total: bool) {
    if total {
        println!("{}", feed.truncated_entry_total());
    }
    println!(
        "{} {} 0 {} {}",
        failed as u8,
        feed.truncated() as u8,
        feed.current_page,
        feed.page_count
    );
    for field in [
        &feed.title,
        &feed.search_template,
        &feed.search_description,
        &feed.next,
        &feed.previous,
        &feed.first,
        &feed.last,
        &feed.shelf,
        &feed.wishlist,
        &feed.history,
    ] {
        value(field);
    }
    entries(feed, &feed.entries);
    entries(feed, &feed.facets);
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let data = std::fs::read(&args[2]).unwrap();
    let size: usize = args[3].parse().unwrap();
    match args[1].as_str() {
        "feed" | "feed-total" => {
            let mut sniff = Sniffer::default();
            let mut parser = None;
            for (i, bytes) in data.chunks(size).enumerate() {
                let Some((kind, rest)) = sniff.select(bytes) else {
                    continue;
                };
                if kind == Format::Json {
                    // O2 will supply this backend. Return the exact bytes for
                    // the SDK JSON oracle, including the opening brace.
                    use std::io::Write;
                    println!("JSON");
                    std::io::stdout()
                        .write_all(&data[i * size + bytes.len() - rest.len()..])
                        .unwrap();
                    return;
                }
                let atom = parser.get_or_insert_with(|| Atom::new(|| Blocks::HOST).unwrap());
                if atom.write(rest).is_err() {
                    break;
                }
            }
            if let Some(mut atom) = parser {
                let failed = atom.finish().is_err();
                report(&atom.into_feed(), failed, args[1] == "feed-total");
            } else {
                report(&Feed::default(), true, args[1] == "feed-total");
            }
        }
        "search" => {
            let mut desc = search::Description::default();
            for bytes in data.chunks(size) {
                if desc.write(bytes).is_err() {
                    break;
                }
            }
            println!("{}", desc.finish().is_err() as u8);
            value(desc.template());
        }
        "template" => {
            let encoded = search::percent_encode(&data[size..]).unwrap();
            value(&encoded);
            value(&search::expand(&data[..size], &encoded).unwrap());
        }
        "deny-feed" => faults(|| {
            let mut parser = Atom::new(|| Blocks::HOST)?;
            for b in data.chunks(size) {
                parser.write(b)?;
            }
            parser.finish()
        }),
        "deny-search" => faults(|| {
            let mut desc = search::Description::default();
            for b in data.chunks(size) {
                desc.write(b)?;
            }
            desc.finish()
        }),
        "deny-template" => faults(|| {
            let query = search::percent_encode(&data[size..])?;
            search::expand(&data[..size], &query).map(drop)
        }),
        _ => panic!("unknown mode"),
    }
}
