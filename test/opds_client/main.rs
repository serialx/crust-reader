//! One process, no networking. C++ owns the script, meter and both traces.
#![allow(dead_code, unused_imports)]
extern crate alloc;
pub use xp_core::{json, utf8, xml};
mod http;
pub(crate) use http as http_transfer;
#[path = "../../rust/crates/xp-core/src/opds/mod.rs"]
mod opds;
// The shipping browser steps (opds/requests.rs) on the firmware module tree.
#[path = "shipping.rs"]
pub mod app;
// The shared transfer module also declares the OTA receiver.
mod ota {
    pub type Sink = unsafe extern "C" fn(*mut core::ffi::c_void, *const u8, usize) -> bool;
}
mod settings {
    pub mod opds {
        // settings/browser.rs put_tokens is compared byte for byte with
        // OPDS_TOKENS.put in test/settings_store (opds-credentials). Here
        // the call and its four fields are compared with persistTokens.
        pub mod browser {
            pub fn put_tokens(key: &[u8], access: &[u8], refresh: &[u8], endpoint: &[u8]) -> bool {
                crate::field(b"persist");
                for value in [key, access, refresh, endpoint] {
                    crate::field(value);
                }
                unsafe { crate::tokenWrite() };
                true
            }
        }
    }
}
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
fn copy(s: &[u8]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    out.try_reserve_exact(s.len())?;
    out.extend_from_slice(s);
    Ok(out)
}

// The script lends thirteen immutable spans for this call: nine case
// fields and the two custom header rows of the server.
#[no_mangle]
unsafe extern "C" fn candidate(input: *const [Bytes; 13], wolf: bool) -> bool {
    let Ok(http) = Http::new(|| Blocks::HOST, |phase| number(phase as u32)) else {
        return false;
    };
    let all = (*input).map(|s| s.slice());
    let fields = [
        all[0], all[1], all[2], all[3], all[4], all[5], all[6], all[7], all[8],
    ];
    let headers = [all[9], all[10], all[11], all[12]];
    match app::catalog::opds::run(fields, headers, http, wolf) {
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
