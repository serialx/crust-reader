//! Synchronous reader and sleep exchange. Native loans end before handing
//! control back to the activity or shutting down the radio.
use super::{alloc::vec::Vec, bookmark_sync, bookmarks::persistence, session_log};
use crate::sync::protocol;
mod native;
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};
use native::{log, with_file, Http};
#[cfg(feature = "app-test")]
use xp_core::sync::json::Model;
use xp_core::sync::{credentials, mapping::Span};

pub(super) mod history;
mod sessions;
type Ptr = *mut c_void;
const CAPACITY: usize = 32 * 1024;

#[repr(C)]
pub(super) struct Loan {
    pub(super) path: Span,
    pub(super) hash: Span,
    pub(super) document: *const c_void,
    pub(super) record: Ptr,
}
#[cfg(feature = "app-test")]
#[repr(C)]
struct Client {
    open: unsafe extern "C" fn(
        Ptr,
        *const c_void,
        Ptr,
        bool,
        *mut Model,
        *mut crate::sync::legacy::Transport,
    ),
    close: unsafe extern "C" fn(Ptr),
}
#[repr(C)]
struct Account {
    user: Span,
    server: Span,
    credentials: bool,
    kosync: bool,
}
#[repr(C)]
struct Reply {
    received: usize,
    status: i32,
    complete: bool,
    overflow: bool,
}
#[repr(u8)]
enum Event {
    BookmarkFailed,
    SessionFailed,
    SleepProgress,
    InvalidUrl,
    HttpFailed,
    Incomplete,
}
// The native caller lends the bytes through the last use of the span.
unsafe fn bytes<'a>(s: Span) -> &'a [u8] {
    if s.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(s.data, s.len)
    }
}
#[repr(align(8))]
struct Slot<const N: usize>([MaybeUninit<usize>; N]);
impl<const N: usize> Slot<N> {
    fn new() -> Self {
        Self([MaybeUninit::uninit(); N])
    }
    fn ptr(&mut self) -> Ptr {
        self.0.as_mut_ptr().cast()
    }
}

pub(super) unsafe fn progress(loan: &Loan, put: bool) -> u32 {
    // SAFETY: the reader or sleep owner holds the document and record until return.
    protocol::progress(loan.document, loan.record, put)
}

#[cfg(feature = "app-test")]
#[inline(never)]
unsafe fn with_client(client: &Client, loan: &Loan, put: bool) -> u32 {
    let mut slot = Slot::<144>::new();
    let raw = slot.ptr();
    let mut model = MaybeUninit::uninit();
    let mut transport = MaybeUninit::uninit();
    (client.open)(
        raw,
        loan.document,
        loan.record,
        put,
        model.as_mut_ptr(),
        transport.as_mut_ptr(),
    );
    let result = crate::sync::legacy::run(
        if put { 3 } else { 2 },
        model.assume_init_ref(),
        transport.assume_init_ref(),
    );
    (client.close)(raw);
    result
}
fn join(parts: &[&[u8]]) -> Option<Vec<u8>> {
    let mut v = Vec::new();
    v.try_reserve_exact(
        parts
            .iter()
            .try_fold(0usize, |n, s| n.checked_add(s.len()))?,
    )
    .ok()?;
    for p in parts {
        v.extend_from_slice(p);
    }
    Some(v)
}
pub(super) unsafe fn sidecar_path(path: Span, read: impl FnOnce(*const c_char, usize)) {
    if let Some(file) = join(&[bytes(path), b".meta.json\0"]) {
        read(file.as_ptr().cast(), 2048);
    }
}
pub(super) unsafe fn sidecar(loan: &Loan) {
    sidecar_path(loan.path, |path, cap| {
        native::sidecar(loan.record, path, cap);
    });
}

impl Account {
    fn build(&self, account: bool, suffix: &[u8], hash: &[u8]) -> Option<Vec<u8>> {
        let (url, http) = credentials::base_url(unsafe { bytes(self.server) });
        join(&[
            if account {
                unsafe { bytes(self.user) }
            } else {
                b""
            },
            if account { b"@" } else { b"" },
            if http { b"http://" } else { b"" },
            url,
            suffix,
            hash,
        ])
    }
}
struct Request {
    http: Http,
    buffer: Vec<u8>,
}
impl Request {
    fn open() -> Option<Self> {
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(CAPACITY).ok()?;
        buffer.resize(CAPACITY, 0);
        Some(Self {
            http: Http::open()?,
            buffer,
        })
    }
    fn ready(&self) -> bool {
        self.http.ready()
    }
    #[inline(never)]
    fn transfer(&mut self, url: &[u8], size: usize) -> usize {
        if !self.ready() || size >= CAPACITY {
            return 0;
        }
        if !self.http.begin(url) {
            log(Event::InvalidUrl, 0);
            return 0;
        }
        let custom = self.http.custom();
        self.http.headers(custom);
        let Some(r) = self.http.send(&mut self.buffer, size) else {
            return 0;
        };
        if r.overflow || r.status != 200 || !r.complete || r.received >= CAPACITY {
            log(
                if r.complete {
                    Event::HttpFailed
                } else {
                    Event::Incomplete
                },
                r.status,
            );
            return 0;
        }
        r.received
    }
}

pub(super) unsafe fn extensions(loan: &Loan) {
    let account = Account::load();
    if !account.credentials || account.kosync {
        return;
    }
    let Some(mut request) = Request::open() else {
        return;
    };
    if !request.ready() {
        return;
    }
    let hash = bytes(loan.hash);
    let Some(url) = account.build(false, b"/api/v1/bookmarks/", hash) else {
        return;
    };
    let n = {
        let Some(probe) = join(&[&url, b"?cursor=0&limit=1"]) else {
            return;
        };
        request.transfer(&probe, 0)
    };
    if session_log::offered(&request.buffer[..n]) {
        if request.bookmarks(bytes(loan.path), hash).is_none() {
            log(Event::BookmarkFailed, 0);
        }
        if request.sessions().is_none() {
            log(Event::SessionFailed, 0);
        }
    }
}

pub(super) struct Bookmarks<'a> {
    request: &'a mut Request,
    url: Vec<u8>,
    path: &'a CStr,
}
impl Bookmarks<'_> {
    pub(super) fn output(&mut self) -> session_log::Output<'_> {
        session_log::Output {
            bytes: &mut self.request.buffer,
            used: 0,
        }
    }
    pub(super) fn transfer(&mut self, cursor: u64, length: usize) -> Option<&[u8]> {
        let received = if length != 0 {
            self.request.transfer(&self.url, length)
        } else {
            let mut digits = [0; 32];
            let cursor = xp_core::json::number::integer(cursor, &mut digits);
            let url = join(&[&self.url, b"?limit=10&cursor=", cursor])?;
            self.request.transfer(&url, 0)
        };
        if received == 0 {
            return None;
        }
        self.request.buffer.get(..received)
    }
    pub(super) fn save(&self, input: &[u8]) -> bool {
        native::mkdir(c"/.crosspoint/bookmarks/");
        native::save(self.path, input)
    }
}
impl Request {
    fn bookmarks(&mut self, book: &[u8], hash: &[u8]) -> Option<()> {
        if !self.ready() {
            return None;
        }
        let mut path = persistence::path(book).ok()?;
        let backup = join(&[&path, b".bak\0"])?;
        path.try_reserve_exact(1).ok()?;
        path.push(0);
        let name = CStr::from_bytes_until_nul(&path).ok()?;
        let backup = CStr::from_bytes_until_nul(&backup).ok()?;
        let interrupted = native::exists(backup);
        if interrupted && native::exists(name) {
            return None;
        }
        let source = if interrupted { backup } else { name };
        let mut merge = |previous: &[u8]| {
            let account = Account::load();
            let url = account.build(false, b"/api/v1/bookmarks/", hash)?;
            let key = account.build(true, b"#", hash)?;
            let mut pages = Bookmarks {
                request: self,
                url,
                path: name,
            };
            bookmark_sync::run(&mut pages, previous, &key)
        };
        if native::exists(source) {
            with_file(c"BKM", source, 50000, merge)
        } else {
            merge(br#"{"bookmarks":[]}"#)
        }
    }
}

pub(super) fn has_credentials() -> bool {
    Account::load().credentials
}

pub(super) fn sleep_account() -> Option<Vec<u8>> {
    let account = Account::load();
    if !account.credentials {
        return None;
    }
    account.build(true, b"", b"")
}

pub(super) unsafe fn upload(get: &Loan, account: &[u8], local: Ptr, clipped: bool) {
    extensions(get);
    if !clipped {
        return;
    }
    let result = progress(get, false);
    if Account::load().build(true, b"", b"").as_deref() != Some(account) {
        return;
    }
    // Match KOReaderSyncClient::Error. A failed pull never authorizes a PUT.
    const OK: u32 = 0;
    const NOT_FOUND: u32 = 6;
    if result != NOT_FOUND
        && !(result == OK && native::percentage(local) >= native::percentage(get.record))
    {
        return;
    }
    native::set_document(local, get.document);
    let put = Loan {
        path: get.path,
        hash: get.hash,
        document: get.document,
        record: local,
    };
    log(Event::SleepProgress, progress(&put, true) as i32);
}

#[cfg(not(any(test, feature = "app-test")))]
#[inline(never)]
pub(super) fn sleep(runtime: &super::abi::Runtime, timeout: bool, start: u8, release: u8) {
    let mut slot = MaybeUninit::<[u64; 92]>::uninit();
    let p = slot.as_mut_ptr().cast();
    let app = super::app().expect("sleep requires the active app");
    // Failed join or cache open discarded the native record. Otherwise Upload
    // holds the C3 guard through the single take and every exit from send.
    unsafe {
        let started = (runtime.sleep_enter)(timeout, p, start);
        let pending = app.sleep_sync.take();
        if started {
            if let Some(book) = pending {
                book.send(app.epub, p.cast());
            }
            (runtime.sleep_enter)(timeout, p, release);
        }
    }
}

#[cfg(feature = "app-test")]
mod host {
    use super::*;
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_progress(client: &Client, loan: &Loan, put: bool) -> u32 {
        with_client(client, loan, put)
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_sessions() -> bool {
        Request::open().and_then(|mut r| r.sessions()).is_some()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_bookmarks(path: Span, hash: Span) -> bool {
        Request::open()
            .and_then(|mut r| r.bookmarks(bytes(path), bytes(hash)))
            .is_some()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_pull(loan: &Loan, clipped: bool) -> u32 {
        extensions(loan);
        if clipped {
            progress(loan, false)
        } else {
            2
        }
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_transfer(
        url: Span,
        probe: Span,
        body: Span,
        out: *mut u8,
        first: *mut usize,
    ) -> usize {
        let Some(mut request) = Request::open() else {
            return 0;
        };
        if probe.len != 0 {
            *first = request.transfer(bytes(probe), 0);
        }
        if body.len >= CAPACITY {
            return 0;
        }
        request.buffer[..body.len].copy_from_slice(bytes(body));
        let n = request.transfer(bytes(url), body.len);
        core::ptr::copy_nonoverlapping(request.buffer.as_ptr(), out, n);
        n
    }
}
