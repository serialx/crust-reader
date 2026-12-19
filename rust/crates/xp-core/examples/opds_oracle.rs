//! Host driver for test/expat_compat. No OPDS parser is linked into xp-core
//! in a normal build yet. The XML core is the regular library dependency.
#[path = "../src/catalog_list/mod.rs"]
mod catalog_list;
#[path = "../src/opds/mod.rs"]
#[allow(dead_code)]
mod opds;
use opds::{atom::Atom, search, Blocks, Consumer, Entry, Error, Feed, Format, Kind, Sniffer};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicUsize, Ordering::Relaxed},
};
use xp_core::{json, utf8, xml};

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

fn catalog_xml(
    mode: &str,
    data: &[u8],
    size: usize,
    sink: impl FnMut(catalog_list::xml::Row) -> Result<(), Error>,
) -> Result<(), Error> {
    use catalog_list::xml::{List, Options};
    let options = Options {
        item: b"response",
        container: b"collection",
        selectors: [
            if mode == "catalog" {
                b"href"
            } else {
                b"link@href"
            },
            b"displayname",
            b"author",
            b"@id",
        ],
        request: b"https://example.org/books/",
        skip_self: true,
        resolve_urls: true,
        extensions: &[b".epub"],
    };
    let mut parser = List::new(options, catalog_list::CAPTURE_BUDGET, sink)?;
    for chunk in data.chunks(size.min(2048)) {
        parser.write(chunk)?;
    }
    parser.finish()
}

fn catalog_json(
    mode: &str,
    data: &[u8],
    size: usize,
    sink: impl FnMut(catalog_list::json::Row) -> Result<(), Error>,
) -> Result<(), Error> {
    use catalog_list::json::{List, Paths};
    let paths = Paths {
        items: if mode == "catalog-nested" {
            b"_embedded.items"
        } else {
            b""
        },
        fields: [
            b"title",
            b"authors.0.name",
            b"id",
            b"link.url",
            b"version",
            b"base",
        ],
        files: b"files",
    };
    let mut parser = List::new(paths, catalog_list::CAPTURE_BUDGET, sink)?;
    for chunk in data.chunks(size.min(1024)) {
        parser.write(chunk)?;
    }
    parser.finish()
}

fn catalog(mode: &str, data: &[u8], size: usize) {
    let deny = mode.starts_with("deny-");
    let mode = mode.strip_prefix("deny-").unwrap_or(mode);
    match mode {
        "catalog" | "catalog-attributes" => {
            if deny {
                return faults(|| catalog_xml(mode, data, size, |_| Ok(())));
            }
            let mut rows = Vec::new();
            let result = catalog_xml(mode, data, size, |row| {
                rows.push(row);
                Ok(())
            });
            println!("{} {}", result.is_ok() as u8, rows.len());
            for row in rows {
                println!("{}", row.directory as u8);
                for field in [row.url, row.title, row.author, row.id] {
                    value(&field)
                }
            }
        }
        "catalog-json" | "catalog-nested" => {
            if deny {
                return faults(|| catalog_json(mode, data, size, |_| Ok(())));
            }
            let mut rows = Vec::new();
            let result = catalog_json(mode, data, size, |row| {
                rows.push(row);
                Ok(())
            });
            println!("{} {}", result.is_ok() as u8, rows.len());
            for row in rows {
                for field in row.fields {
                    value(&field)
                }
                println!("{}", row.files.len());
                for file in row.files {
                    value(&file)
                }
            }
        }
        _ => panic!("unknown catalog mode"),
    }
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let data = std::fs::read(&args[2]).unwrap();
    let size: usize = args[3].parse().unwrap();
    match args[1].as_str() {
        mode if mode.starts_with("catalog") || mode.starts_with("deny-catalog") => {
            catalog(mode, &data, size)
        }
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
