//! Synchronous reader and sleep exchange. Native loans end before handing
//! control back to the activity or shutting down the radio.
use super::{abi::Text, alloc::vec::Vec, bookmark_sync, bookmarks::persistence, session_log};
use crate::{
    hal::{clock, time},
    sync::protocol,
};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};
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
#[repr(C)]
struct Http {
    account: unsafe extern "C" fn() -> Account,
    open: unsafe extern "C" fn() -> Ptr,
    close: unsafe extern "C" fn(Ptr),
    heap: unsafe extern "C" fn(*mut usize, *mut usize),
    begin: unsafe extern "C" fn(Ptr, Span) -> bool,
    custom: unsafe extern "C" fn(usize, bool) -> Span,
    header: unsafe extern "C" fn(Ptr, Span, Span),
    credential: unsafe extern "C" fn(Ptr, Span, bool),
    send: unsafe extern "C" fn(Ptr, *const c_char, *mut u8, usize, usize) -> Reply,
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
#[repr(C)]
struct Exchange {
    http: *const Http,
    exists: unsafe extern "C" fn(*const c_char) -> bool,
    read: unsafe extern "C" fn(Ptr, *const c_char, *const c_char, usize) -> Span,
    release: unsafe extern "C" fn(Ptr),
    sidecar: unsafe extern "C" fn(Ptr, *const c_char, *const c_char, usize),
    mkdir: unsafe extern "C" fn(*const c_char),
    save: unsafe extern "C" fn(*const c_char, Span) -> bool,
    open: unsafe extern "C" fn(Ptr, *const c_char) -> bool,
    size: unsafe extern "C" fn(Ptr) -> usize,
    read_at: unsafe extern "C" fn(Ptr, usize, *mut u8, usize) -> i32,
    close: unsafe extern "C" fn(Ptr),
    mac: unsafe extern "C" fn(*mut u8),
    time: unsafe extern "C" fn() -> *const time::Services,
    clock: unsafe extern "C" fn(*mut clock::Services) -> *mut clock::Clock,
    age: unsafe extern "C" fn() -> u32,
    percentage: unsafe extern "C" fn(Ptr) -> f32,
    set_document: unsafe extern "C" fn(Ptr, *const c_void),
    log: Option<unsafe extern "C" fn(Event, i32)>,
}
unsafe extern "C" {
    #[link_name = "XP_SYNC_EXCHANGE"]
    static IO: Exchange;
    fn xp_bookmark_digest(xpath: Text, out: *mut u8) -> bool;
}

fn log(event: Event, result: i32) {
    unsafe {
        if let Some(write) = IO.log {
            write(event, result);
        }
    }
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
        (IO.sidecar)(loan.record, c"KOSync".as_ptr(), path, cap);
    });
}

impl Account {
    fn load() -> Self {
        unsafe { ((*IO.http).account)() }
    }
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
struct Request<'a> {
    http: &'a Http,
    client: Ptr,
    buffer: Vec<u8>,
}
impl Drop for Request<'_> {
    fn drop(&mut self) {
        unsafe { (self.http.close)(self.client) }
    }
}
impl<'a> Request<'a> {
    fn open(http: &'a Http) -> Option<Self> {
        let mut buffer = Vec::new();
        buffer.try_reserve_exact(CAPACITY).ok()?;
        buffer.resize(CAPACITY, 0);
        let client = unsafe { (http.open)() };
        if client.is_null() {
            return None;
        }
        Some(Self {
            http,
            client,
            buffer,
        })
    }
    fn ready(&self) -> bool {
        let (mut free, mut block) = (0, 0);
        unsafe { (self.http.heap)(&mut free, &mut block) };
        free >= 40000 && block >= 20000
    }
    #[inline(never)]
    fn transfer(&mut self, url: &[u8], size: usize) -> usize {
        let h = self.http;
        let c = self.client;
        if !self.ready() || size >= CAPACITY {
            return 0;
        }
        // Header spans live only until addHeader has copied them.
        unsafe {
            if !(h.begin)(c, Span::new(url)) {
                log(Event::InvalidUrl, 0);
                return 0;
            }
            let mut custom = false;
            for i in 0..2 {
                let name = (h.custom)(i, false);
                if name.len == 0 {
                    continue;
                }
                (h.header)(c, name, (h.custom)(i, true));
                custom |= bytes(name)
                    .split(|b| *b == 0)
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(b"Authorization");
            }
            (h.header)(c, Span::new(b"x-auth-user"), (h.account)().user);
            (h.credential)(c, Span::new(b"x-auth-key"), false);
            if !custom {
                (h.credential)(c, Span::new(b"Authorization"), true);
            }
            (h.header)(
                c,
                Span::new(b"Content-Type"),
                Span::new(b"application/json"),
            );
            let method = if size == 0 { c"GET" } else { c"PUT" };
            let r = (h.send)(c, method.as_ptr(), self.buffer.as_mut_ptr(), size, CAPACITY);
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
}

pub(super) unsafe fn extensions(loan: &Loan) {
    let account = Account::load();
    if !account.credentials || account.kosync {
        return;
    }
    let Some(mut request) = Request::open(&*IO.http) else {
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
    if session_log::xp_sync_offered(Text::from_bytes(&request.buffer[..n])) {
        if request.bookmarks(bytes(loan.path), hash).is_none() {
            log(Event::BookmarkFailed, 0);
        }
        if request.sessions().is_none() {
            log(Event::SessionFailed, 0);
        }
    }
}

fn with_file<T>(
    module: &CStr,
    path: *const c_char,
    cap: usize,
    f: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    let mut slot = Slot::<6>::new();
    let raw = slot.ptr();
    // read constructs a string even on failure. No borrow escapes release.
    unsafe {
        let input = (IO.read)(raw, module.as_ptr(), path, cap);
        let result = if input.len == 0 {
            None
        } else {
            f(bytes(input))
        };
        (IO.release)(raw);
        result
    }
}

struct Bookmarks<'a, 'b> {
    request: &'a mut Request<'b>,
    url: Vec<u8>,
    path: *const c_char,
}
unsafe extern "C" fn page(ctx: Ptr, cursor: u64, length: usize) -> usize {
    let b = &mut *ctx.cast::<Bookmarks>();
    if length != 0 {
        return b.request.transfer(&b.url, length);
    }
    let mut digits = [0; 32];
    let cursor = xp_core::json::number::integer(cursor, &mut digits);
    let Some(url) = join(&[&b.url, b"?limit=10&cursor=", cursor]) else {
        return 0;
    };
    b.request.transfer(&url, 0)
}
unsafe extern "C" fn save(ctx: Ptr, input: Text) -> bool {
    (IO.mkdir)(c"/.crosspoint/bookmarks/".as_ptr());
    (IO.save)(
        (*ctx.cast::<Bookmarks>()).path,
        Span::new(input.bytes().unwrap_or_default()),
    )
}
impl Request<'_> {
    fn bookmarks(&mut self, book: &[u8], hash: &[u8]) -> Option<()> {
        if !self.ready() {
            return None;
        }
        let mut path = persistence::path(book).ok()?;
        let backup = join(&[&path, b".bak\0"])?;
        path.try_reserve_exact(1).ok()?;
        path.push(0);
        let name = path.as_ptr().cast();
        unsafe {
            let interrupted = (IO.exists)(backup.as_ptr().cast());
            if interrupted && (IO.exists)(name) {
                return None;
            }
            let source = if interrupted {
                backup.as_ptr().cast()
            } else {
                name
            };
            let mut merge = |previous: &[u8]| {
                let account = Account::load();
                let url = account.build(false, b"/api/v1/bookmarks/", hash)?;
                let key = account.build(true, b"#", hash)?;
                let buffer = self.buffer.as_mut_ptr();
                let mut b = Bookmarks {
                    request: self,
                    url,
                    path: name,
                };
                let ports = bookmark_sync::Ports {
                    ctx: core::ptr::from_mut(&mut b).cast(),
                    hash: xp_bookmark_digest,
                    transfer: page,
                    save,
                };
                bookmark_sync::xp_bookmark_sync(
                    &ports,
                    Text::from_bytes(previous),
                    Text::from_bytes(&key),
                    buffer,
                    CAPACITY,
                )
                .then_some(())
            };
            if (IO.exists)(source) {
                with_file(c"BKM", source, 50000, merge)
            } else {
                merge(br#"{"bookmarks":[]}"#)
            }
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
        && !(result == OK && (IO.percentage)(local) >= (IO.percentage)(get.record))
    {
        return;
    }
    (IO.set_document)(local, get.document);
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
        Request::open(&*IO.http)
            .and_then(|mut r| r.sessions())
            .is_some()
    }
    #[no_mangle]
    unsafe extern "C" fn xp_test_sync_bookmarks(path: Span, hash: Span) -> bool {
        Request::open(&*IO.http)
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
        http: &Http,
        url: Span,
        probe: Span,
        body: Span,
        out: *mut u8,
        first: *mut usize,
    ) -> usize {
        let Some(mut request) = Request::open(http) else {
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
