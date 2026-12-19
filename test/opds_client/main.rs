//! One process, no networking. C++ owns the script, meter and both traces.
#![allow(dead_code, unused_imports)]
extern crate alloc;
pub use xp_core::{json, utf8, xml};
mod http;
#[path = "../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
mod visit;
mod book_io {
    pub fn xp_book_ascii_space(c: u8) -> bool {
        c.is_ascii_whitespace()
    }
}
use http::{
    opds::{self as http_opds, Downloads, Http},
    Bytes,
};
use opds::{client::*, Blocks, Error};
use std::alloc::{GlobalAlloc, Layout, System};
use visit::{adapter::Catalog, browser::Client as _, Store};

extern "C" {
    fn allocateRust(n: usize) -> bool;
    fn freeRust(n: usize);
    fn traceNumber(n: u32);
    fn traceField(b: Bytes);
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
/// CatalogActivity::downloadFile stand-in: a second HTTP owner, as the
/// device sends books outside the catalog client.
struct Files {
    http: Http,
    failed: bool,
}
impl Downloads for Files {
    fn download(
        &mut self,
        url: &[u8],
        user: &[u8],
        password: &[u8],
        headers: &[(&[u8], &[u8])],
    ) -> u32 {
        let auth = Auth {
            username: user,
            password,
            bearer: b"",
            headers,
        };
        self.http
            .download(url, auth, b"/book.epub")
            .unwrap_or_else(|_| {
                self.failed = true;
                2
            })
    }
    fn last_status(&self) -> i32 {
        self.http.last_status
    }
    fn last_redirected(&self) -> bool {
        self.http.last_redirected
    }
    fn cancelled(&self) -> bool {
        false
    }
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
    let book = kind == b"book";
    match kind {
        b"book" => {
            let mut files = Files {
                http: Http::new(|| Blocks::HOST, |_| unreachable!())?,
                failed: false,
            };
            let mut origin = Vec::new();
            if !root.is_empty() {
                origin = catalog.client.http.resolve(root, b"")?;
            }
            let mut oom = false;
            let result = http_opds::download_book(
                &mut catalog.client,
                url,
                &origin,
                &mut files,
                |client, _| match client.authenticate_download(url) {
                    Ok(ok) => ok,
                    Err(Failure::Allocation) => {
                        oom = true;
                        false
                    }
                    Err(_) => false,
                },
            )?;
            if files.failed || oom {
                return Err(Error::Allocation);
            }
            number(result);
            number(files.http.last_status as u32);
            number(files.http.last_redirected as u32);
        }
        b"cover" => {
            number(http_opds::download_cover(
                &mut catalog.client,
                url,
                b"/cover.jpg",
            )?);
        }
        b"license" => {
            let mut text = Vec::new();
            let response =
                http_opds::fetch_license(&mut catalog.client, url, 256 * 1024, &mut text)?;
            number(response.ok as u32);
            number(response.status as u32);
            field(&text);
        }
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
    if !book {
        number(catalog.client.http.last_status as u32);
        number(catalog.client.http.last_redirected as u32);
    }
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

// The script lends nine immutable spans for this call.
#[no_mangle]
unsafe extern "C" fn candidate(input: *const [Bytes; 9], wolf: bool) -> bool {
    let Ok(http) = Http::new(|| Blocks::HOST, |phase| number(phase as u32)) else {
        return false;
    };
    match run((*input).map(|s| s.slice()), http, wolf) {
        Ok(()) => true,
        Err(Error::Allocation) => false,
        Err(Error::Invalid) => unreachable!(),
    }
}

// Caller supplies five writable size_t slots and rejects the first begin.
#[no_mangle]
unsafe extern "C" fn hostChecks(sizes: *mut [usize; 5]) {
    use std::mem::size_of;
    let mut http = Http::new(|| Blocks::HOST, |_| unreachable!()).unwrap();
    let request =
        opds::auth::Login::start(b"https://fixture.invalid/", b"", b"", b"fixture").unwrap();
    assert!(matches!(
        http.hop(request, opds::auth::TIMEOUT_MS),
        Err(Error::Invalid)
    ));
    *sizes = [
        size_of::<Client<Http>>(),
        size_of::<Auth>(),
        size_of::<Response>(),
        size_of::<Http>(),
        size_of::<opds::auth::Login>(),
    ];
}
