//! One process, no networking. C++ owns the script, meter and both traces.
#![allow(dead_code, unused_imports)]
extern crate alloc;
pub use xp_core::{json, xml};
mod http;
#[path = "../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
mod visit;
mod book_io {
    pub fn xp_book_ascii_space(c: u8) -> bool {
        c.is_ascii_whitespace()
    }
}
use http::{opds::Http, Bytes, Leaves};
use opds::{client::*, Blocks, Error};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    ffi::c_void,
};
use visit::{adapter::Catalog, browser::Client as _, Store};

extern "C" {
    fn allocateRust(n: usize) -> bool;
    fn freeRust(n: usize);
    fn traceNumber(n: u32);
    fn traceField(b: Bytes);
    fn currentChallenge(p: *mut c_void) -> Bytes;
    fn headerAt(p: *mut c_void, index: usize, k: *mut Bytes, v: *mut Bytes) -> bool;
    fn tokenWrite();
}
struct Meter;
#[global_allocator]
static ALLOC: Meter = Meter;
// The C++ driver calls the candidate serially. Its counters use no heap.
unsafe impl GlobalAlloc for Meter {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        if !allocateRust(l.size()) {
            return std::ptr::null_mut();
        }
        let p = System.alloc(l);
        if p.is_null() {
            freeRust(l.size());
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        freeRust(l.size());
        System.dealloc(p, l)
    }
}
fn number(n: u32) {
    unsafe { traceNumber(n) }
}
fn field(s: &[u8]) {
    unsafe { traceField(Bytes::from_slice(s)) }
}
fn auth(a: Auth) {
    field(a.username);
    field(a.password);
    field(a.bearer);
    for &(k, v) in a.headers {
        field(k);
        field(v);
    }
    field(b"")
}
fn run(input: [&[u8]; 9], http: Http, wolf: bool) -> Result<(), Error> {
    let [kind, url, username, password, language, access, refresh, endpoint, root] = input;
    let server = Server {
        url: root,
        username,
        password,
        language,
        headers: &[(b"X-Proxy", b"one"), (b"X-Other", b"two")],
        implicit_version: wolf.then_some(b"fixture"),
    };
    let tokens = Tokens {
        access: copy(access)?,
        refresh: copy(refresh)?,
        endpoint: copy(endpoint)?,
    };
    let mut catalog = Catalog {
        client: Client::new(http, server, tokens),
        visit: Store,
        rows: None,
    };
    catalog.client.reset_auth();
    if kind == b"reload" {
        catalog.fetch(url).map_err(|_| Error::Allocation)?;
        assert!(catalog
            .rows
            .as_ref()
            .is_some_and(|rows| !rows.entries.is_empty()));
    }
    match kind {
        b"download" => {
            auth(catalog.client.download_auth(url));
            let ok = catalog
                .client
                .authenticate_download(url)
                .map_err(|_| Error::Allocation)?;
            number(ok as u32);
        }
        b"description" => match catalog.client.description(url) {
            Ok(template) => {
                number(1);
                field(&template);
            }
            Err(Error::Invalid) => {
                number(0);
                field(b"");
            }
            Err(e) => return Err(e),
        },
        b"publication" => match catalog.client.publication(url) {
            Ok(p) => {
                number(1);
                field(&p.entry.title);
                field(&p.entry.author);
                field(&p.entry.href);
                field(&p.entry.cover_href);
            }
            Err(Error::Invalid) => {
                number(0);
                for _ in 0..4 {
                    field(b"");
                }
            }
            Err(e) => return Err(e),
        },
        b"indirect" => match catalog.client.indirect(url) {
            Ok((link, epub)) => {
                number(1);
                field(&link);
                number(epub as u32);
            }
            Err(Error::Invalid) => {
                number(0);
                field(b"");
                number(0);
            }
            Err(e) => return Err(e),
        },
        _ => match catalog.fetch(url) {
            Ok(links) => {
                number(0);
                let feed = catalog.rows.as_ref().unwrap();
                field(&feed.title);
                field(links.template.bytes());
                field(links.description.bytes());
                for page in links.pages {
                    field(page.bytes());
                }
                number(feed.entries.len() as u32);
                for row in &feed.entries {
                    field(feed.arena.get(row.title));
                    field(feed.arena.get(row.href));
                }
            }
            Err(Failure::Allocation) => {
                assert!(!catalog.tokens_dirty());
                return Err(Error::Allocation);
            }
            Err(Failure::AuthFailed) => number(1),
            Err(Failure::CredentialsMissing) => number(2),
            Err(Failure::ParseFailed) => number(3),
            Err(Failure::FetchFailed) => number(4),
        },
    }
    number(catalog.client.http.last_status as u32);
    number(catalog.client.http.last_redirected as u32);
    number(catalog.client.basic() as u32);
    number(catalog.client.missing() as u32);
    number(catalog.tokens_dirty() as u32);
    if catalog.tokens_dirty() {
        assert!(catalog.persist_tokens());
    }
    for target in [
        root,
        url,
        b"HTTPS://x@A.TEST:443/d",
        b"http://a.test/d",
        b"https://a.test:444/d",
        b"https://b.test/d",
    ] {
        auth(catalog.client.download_auth(target));
    }
    Ok(())
}

unsafe fn current(p: *mut c_void) -> Bytes {
    currentChallenge(p)
}
// All arguments are call-duration loans. The script owns exactly nine
// immutable spans, exclusive client storage and the physical leaf table.
#[no_mangle]
unsafe extern "C" fn candidate(
    input: *const [Bytes; 9],
    leaves: &Leaves,
    storage: *mut c_void,
    wolf: bool,
) -> bool {
    let http = Http::new(
        leaves,
        storage,
        current,
        |p, i| {
            let (mut k, mut v) = (Bytes::EMPTY, Bytes::EMPTY);
            headerAt(p, i, &mut k, &mut v).then_some((k, v))
        },
        || Blocks::HOST,
        |phase| number(phase as u32),
    );
    match run((*input).map(|s| s.slice()), http, wolf) {
        Ok(()) => true,
        Err(Error::Allocation) => false,
        Err(Error::Invalid) => unreachable!(),
    }
}

// Caller supplies five writable size_t slots.
#[no_mangle]
unsafe extern "C" fn hostSizes(sizes: *mut [usize; 5]) {
    use std::mem::size_of;
    *sizes = [
        size_of::<Client<Http>>(),
        size_of::<Auth>(),
        size_of::<Response>(),
        size_of::<Http>(),
        size_of::<opds::auth::Login>(),
    ];
}
