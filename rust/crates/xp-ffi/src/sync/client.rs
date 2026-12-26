//! One stack loan covers a complete SDK request. The SDK keeps pointers into
//! its own members, so only the guard moves, never the native object.
use super::{run, Method};
use core::{
    ffi::{c_char, c_void},
    marker::PhantomData,
    mem::MaybeUninit,
};
use xp_core::sync::mapping::{Rich, Span};

type Raw = *mut c_void;
#[repr(C)]
pub(super) struct Account {
    pub user: Span,
    pub server: Span,
    pub password: bool,
    pub server_type: u8,
}
#[repr(C)]
struct Header {
    name: Span,
    value: Span,
}
#[repr(C)]
struct Heap {
    available: usize,
    largest: usize,
}
#[repr(C)]
pub(super) struct Fields {
    pub filename: Span,
    pub title: Span,
    pub authors: Span,
    pub extra: Span,
    pub isbn: Span,
    pub asin: Span,
    pub series: Span,
    pub index: f32,
    pub has_index: bool,
}
#[repr(C)]
pub(super) struct Input {
    pub document: Span,
    pub progress: Span,
    pub xpath: Span,
    pub metadata: Fields,
    pub rich: Rich,
    pub percentage: f32,
    pub has_metadata: bool,
    pub has_position: bool,
}
#[repr(C)]
pub(super) struct Path {
    pub text: Span,
    pub inner: usize,
    pub outer: bool,
}
#[repr(C)]
pub(super) struct Output {
    pub document: Span,
    pub device: Span,
    pub device_id: Span,
    pub progress: Path,
    pub xpath: Path,
    pub timestamp: i64,
    pub rich: Rich,
    pub percentage: f32,
    pub has_position: bool,
}

unsafe extern "C" {
    fn xp_ko_open(slot: Raw, document: *const c_void, output: Raw);
    fn xp_ko_close(slot: Raw);
    safe fn xp_ko_account() -> Account;
    fn xp_ko_secret(slot: Raw, basic: bool) -> Span;
    fn xp_ko_custom(index: usize) -> Header;
    fn xp_ko_document(slot: Raw) -> Span;
    fn xp_ko_input(record: *const c_void, out: *mut Input);
    fn xp_ko_receive(slot: Raw, value: &Output);
    safe fn xp_ko_status(code: i32);
    fn xp_ko_url(slot: Raw, s: Span);
    fn xp_ko_body(slot: Raw, s: Span);
    fn xp_ko_heap(slot: Raw) -> Heap;
    fn xp_ko_begin(slot: Raw) -> bool;
    fn xp_ko_header(slot: Raw, key: Span, value: Span);
    fn xp_ko_get(slot: Raw) -> i32;
    fn xp_ko_send(slot: Raw, method: *const c_char) -> i32;
    fn xp_ko_response(slot: Raw) -> Span;
    fn xp_ko_end(slot: Raw);
    fn xp_ko_log(slot: Raw, event: u32, value: i32);
}

#[repr(align(8))]
struct Slot([MaybeUninit<usize>; 144]);
pub(super) struct Session<'a> {
    raw: Raw,
    record: Raw,
    _slot: PhantomData<&'a mut Slot>,
}
impl Drop for Session<'_> {
    fn drop(&mut self) {
        // SAFETY: constructed exactly once in execute, still in its original slot.
        unsafe { xp_ko_close(self.raw) }
    }
}
impl<'a> Session<'a> {
    fn open(slot: &'a mut Slot, method: Method, document: *const c_void, record: Raw) -> Self {
        let raw = slot.0.as_mut_ptr().cast();
        // SAFETY: C++ checks the size and alignment. The slot outlives the guard and never moves.
        unsafe {
            xp_ko_open(
                raw,
                document,
                if method == Method::Get {
                    record
                } else {
                    core::ptr::null_mut()
                },
            )
        }
        Self {
            raw,
            record,
            _slot: PhantomData,
        }
    }
    pub fn account(&self) -> Account {
        xp_ko_account()
    }
    pub fn status(&self, code: i32) {
        xp_ko_status(code)
    }
    pub fn log(&self, event: u32, value: i32) {
        // SAFETY: only internal diagnostics and bounded JSON error codes reach the logger.
        unsafe { xp_ko_log(self.raw, event, value) }
    }
    pub fn upload(&self) -> Input {
        let mut out = MaybeUninit::uninit();
        // SAFETY: only PUT calls this with a borrowed initialized record. All fields are filled.
        unsafe {
            xp_ko_input(self.record, out.as_mut_ptr());
            out.assume_init()
        }
    }
    pub fn document(&self) -> Span {
        // SAFETY: GET holds the native string for the entire session.
        unsafe { xp_ko_document(self.raw) }
    }
    pub fn receive(&self, value: &Output) {
        // SAFETY: GET owns the destination and all decoded spans are copied before return.
        unsafe { xp_ko_receive(self.raw, value) }
    }
    pub fn url(&self, part: &[u8]) {
        // SAFETY: native string copies the slice synchronously.
        unsafe { xp_ko_url(self.raw, Span::new(part)) }
    }
    pub fn append(&self, part: &[u8]) {
        // SAFETY: native string copies the slice synchronously.
        unsafe { xp_ko_body(self.raw, Span::new(part)) }
    }
    pub fn ready(&self) -> bool {
        // SAFETY: writes only the diagnostic heap counters in this live session.
        let h = unsafe { xp_ko_heap(self.raw) };
        h.available >= 35000 && h.largest >= 20000
    }
    pub fn begin(&self) -> bool {
        // SAFETY: one begin per slot, after URL construction.
        unsafe { xp_ko_begin(self.raw) }
    }
    pub fn header(&self, key: &[u8], value: Span) {
        // SAFETY: both header spans are copied before the SDK releases the temporary.
        unsafe { xp_ko_header(self.raw, Span::new(key), value) }
    }
    pub fn custom(&self) {
        for index in 0..2 {
            // SAFETY: both configured header slots exist and stay borrowed through addHeader.
            unsafe {
                let h = xp_ko_custom(index);
                if h.name.len != 0 {
                    xp_ko_header(self.raw, h.name, h.value)
                }
            }
        }
    }
    pub fn secret(&self, basic: bool) -> Span {
        // SAFETY: the caller immediately writes the span before another header or secret.
        unsafe { xp_ko_secret(self.raw, basic) }
    }
    pub fn send(&self, method: Method) -> i32 {
        // SAFETY: begin succeeded. The method is static and the SDK owns the payload.
        unsafe {
            match method {
                Method::Create => xp_ko_send(self.raw, c"POST".as_ptr()),
                Method::Put => xp_ko_send(self.raw, c"PUT".as_ptr()),
                _ => xp_ko_get(self.raw),
            }
        }
    }
    pub fn response(&self) -> &[u8] {
        // SAFETY: the SDK keeps its response through end() until slot destruction.
        unsafe { view(xp_ko_response(self.raw)) }
    }
    pub fn end(&self) {
        // SAFETY: the socket is open and belongs to this session.
        unsafe { xp_ko_end(self.raw) }
    }
}

/// The native owner must keep the span live throughout the returned borrow.
pub(super) unsafe fn view<'a>(s: Span) -> &'a [u8] {
    if s.len == 0 {
        return &[];
    }
    // SAFETY: nonempty native strings are contiguous, initialized and bounded by isize::MAX.
    unsafe { core::slice::from_raw_parts(s.data, s.len) }
}

#[inline(never)]
fn execute(method: Method, document: *const c_void, record: Raw) -> u32 {
    let mut slot = Slot([MaybeUninit::uninit(); 144]);
    let session = Session::open(&mut slot, method, document, record);
    run(method, &session)
}

/// # Safety
/// PUT borrows a native progress record. GET also borrows a document and has exclusive output.
pub(crate) unsafe fn progress(document: *const c_void, record: Raw, put: bool) -> u32 {
    execute(
        if put { Method::Put } else { Method::Get },
        document,
        record,
    )
}
#[no_mangle]
pub extern "C" fn xp_ko_login(create: bool) -> u32 {
    login(create)
}
pub(crate) fn login(create: bool) -> u32 {
    execute(
        if create { Method::Create } else { Method::Auth },
        core::ptr::null(),
        core::ptr::null_mut(),
    )
}
#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_ko_test_progress(
    document: *const c_void,
    record: Raw,
    put: bool,
) -> u32 {
    // SAFETY: same native record contract as the reader loan.
    unsafe { progress(document, record, put) }
}
