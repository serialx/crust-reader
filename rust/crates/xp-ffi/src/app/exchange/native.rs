// SAFETY(unsafe_code): Platform bindings to C++ HalFile, store, SDK client and clock objects.
//! Native storage objects stay at the address where the HAL constructed them.
use super::{bytes, Account, Event, Ptr, Reply, Slot, Span};
use crate::hal::{clock, time};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

unsafe extern "C" {
    fn xp_bookmark_digest(xpath: crate::app::abi::Text, out: &mut [u8; 16]) -> bool;
    safe fn xp_history_filename() -> bool;
    safe fn xp_history_zone(start: i64) -> i32;
    fn xp_history_write(buffer: *mut u8, length: usize) -> bool;

    safe fn xp_extension_account() -> Account;
    safe fn xp_extension_open() -> Ptr;
    fn xp_extension_close(client: Ptr);
    safe fn xp_extension_heap(free: &mut usize, largest: &mut usize);
    fn xp_extension_begin(client: Ptr, url: Span) -> bool;
    fn xp_extension_custom(index: usize, value: bool) -> Span;
    fn xp_extension_header(client: Ptr, key: Span, value: Span);
    fn xp_extension_credential(client: Ptr, key: Span, basic: bool);
    fn xp_extension_send(
        client: Ptr,
        method: *const c_char,
        buffer: *mut u8,
        size: usize,
        capacity: usize,
    ) -> Reply;

    fn xp_exchange_exists(path: *const c_char) -> bool;
    fn xp_exchange_read(slot: Ptr, module: *const c_char, path: *const c_char, cap: usize) -> Span;
    fn xp_exchange_release(slot: Ptr);
    fn xp_exchange_sidecar(record: Ptr, module: *const c_char, path: *const c_char, cap: usize);
    fn xp_exchange_mkdir(path: *const c_char);
    fn xp_exchange_save(path: *const c_char, data: Span) -> bool;
    fn xp_exchange_open(slot: Ptr, path: *const c_char) -> bool;
    fn xp_exchange_size(slot: Ptr) -> usize;
    fn xp_exchange_read_at(slot: Ptr, offset: usize, buf: *mut u8, len: usize) -> i32;
    fn xp_exchange_close(slot: Ptr);
    safe fn xp_exchange_mac(mac: &mut [u8; 6]);
    safe fn xp_exchange_time() -> *const time::Services;
    fn xp_exchange_clock(services: *mut clock::Services) -> *mut clock::Clock;
    safe fn xp_exchange_age() -> u32;
    fn xp_exchange_percentage(record: Ptr) -> f32;
    fn xp_exchange_set_document(record: Ptr, document: *const c_void);
    safe fn xp_exchange_log(event: Event, result: i32);
}

pub(super) fn log(event: Event, result: i32) {
    xp_exchange_log(event, result)
}

impl Account {
    pub(super) fn load() -> Self {
        xp_extension_account()
    }
}
pub(super) struct Http(Ptr);
impl Drop for Http {
    fn drop(&mut self) {
        // SAFETY: only open constructs the unique handle and rejects null.
        unsafe { xp_extension_close(self.0) }
    }
}
impl Http {
    pub(super) fn open() -> Option<Self> {
        let raw = xp_extension_open();
        if raw.is_null() {
            None
        } else {
            Some(Self(raw))
        }
    }
    pub(super) fn ready(&self) -> bool {
        let (mut free, mut largest) = (0, 0);
        xp_extension_heap(&mut free, &mut largest);
        free >= 40000 && largest >= 20000
    }
    pub(super) fn begin(&mut self, url: &[u8]) -> bool {
        // SAFETY: begin copies the URL before return. The handle lives until drop.
        unsafe { xp_extension_begin(self.0, Span::new(url)) }
    }
    pub(super) fn custom(&mut self) -> bool {
        let mut authorization = false;
        // SAFETY: the store has two slots. Header copies both spans synchronously.
        unsafe {
            for i in 0..2 {
                let name = xp_extension_custom(i, false);
                if name.len == 0 {
                    continue;
                }
                xp_extension_header(self.0, name, xp_extension_custom(i, true));
                authorization |= bytes(name)
                    .split(|b| *b == 0)
                    .next()
                    .unwrap_or_default()
                    .eq_ignore_ascii_case(b"Authorization");
            }
        }
        authorization
    }
    pub(super) fn headers(&mut self, custom: bool) {
        // SAFETY: the caller holds the HTTP handle. The SDK copies every field.
        unsafe {
            xp_extension_header(self.0, Span::new(b"x-auth-user"), Account::load().user);
            xp_extension_credential(self.0, Span::new(b"x-auth-key"), false);
            if !custom {
                xp_extension_credential(self.0, Span::new(b"Authorization"), true);
            }
            xp_extension_header(
                self.0,
                Span::new(b"Content-Type"),
                Span::new(b"application/json"),
            );
        }
    }
    pub(super) fn send(&mut self, buffer: &mut [u8], size: usize) -> Option<Reply> {
        if size >= buffer.len() {
            return None;
        }
        let method = if size == 0 { c"GET" } else { c"PUT" };
        // SAFETY: the SDK consumes the prefix before filling the same bounded buffer.
        Some(unsafe {
            xp_extension_send(
                self.0,
                method.as_ptr(),
                buffer.as_mut_ptr(),
                size,
                buffer.len(),
            )
        })
    }
}
pub(super) fn exists(path: &CStr) -> bool {
    // SAFETY: the path stays terminated for the call.
    unsafe { xp_exchange_exists(path.as_ptr()) }
}
pub(super) fn save(path: &CStr, data: &[u8]) -> bool {
    // SAFETY: both borrows live through atomic replacement.
    unsafe { xp_exchange_save(path.as_ptr(), Span::new(data)) }
}
pub(super) fn mkdir(path: &CStr) {
    // SAFETY: mkdir reads only this terminated path.
    unsafe { xp_exchange_mkdir(path.as_ptr()) }
}
pub(super) fn with_file<T>(
    module: &CStr,
    path: &CStr,
    cap: usize,
    f: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    struct StringGuard(Ptr);
    impl Drop for StringGuard {
        fn drop(&mut self) {
            // SAFETY: read constructs one string in the caller's aligned slot even on failure.
            unsafe { xp_exchange_release(self.0) }
        }
    }
    let mut slot = Slot::<6>::new();
    let raw = slot.ptr();
    // SAFETY: C++ verifies the slot size and alignment. The slice cannot escape f.
    unsafe {
        let input = xp_exchange_read(raw, module.as_ptr(), path.as_ptr(), cap);
        let _guard = StringGuard(raw);
        if input.len == 0 {
            None
        } else {
            f(bytes(input))
        }
    }
}

pub(super) struct LogFile<'a>(&'a mut Slot<12>);
impl Drop for LogFile<'_> {
    fn drop(&mut self) {
        // SAFETY: only a successful open creates this unique loan.
        unsafe { xp_exchange_close(self.0.ptr()) }
    }
}
impl<'a> LogFile<'a> {
    pub(super) fn open(slot: &'a mut Slot<12>, path: &CStr) -> Option<Self> {
        // SAFETY: C++ verifies slot size and alignment and destroys failed opens.
        unsafe { xp_exchange_open(slot.ptr(), path.as_ptr()) }.then(|| Self(slot))
    }
    pub(super) fn size(&mut self) -> usize {
        // SAFETY: the open file remains in the borrowed slot.
        unsafe { xp_exchange_size(self.0.ptr()) }
    }
    pub(super) fn read_at<'b>(&mut self, offset: usize, buf: &'b mut [u8]) -> Option<&'b [u8]> {
        // SAFETY: read is synchronous and bounded by the supplied slice.
        let n = unsafe { xp_exchange_read_at(self.0.ptr(), offset, buf.as_mut_ptr(), buf.len()) };
        buf.get(..usize::try_from(n).ok()?)
            .filter(|s| !s.is_empty())
    }
}
pub(super) fn mac() -> [u8; 6] {
    let mut mac = [0; 6];
    xp_exchange_mac(&mut mac);
    mac
}
pub(super) fn trusted() -> i64 {
    // SAFETY: the platform owns this static trusted time service.
    unsafe { time::xp_hal_time_now(xp_exchange_time()) }
}
pub(super) fn chip() -> Option<i64> {
    let mut services = MaybeUninit::uninit();
    let mut utc = 0;
    // SAFETY: readContext initializes the services for this single synchronous read.
    unsafe {
        let state = xp_exchange_clock(services.as_mut_ptr());
        if !clock::xp_hal_clock_read(state, services.as_ptr(), &mut utc) {
            return None;
        }
    }
    let age = xp_exchange_age();
    if age >= 30_000 {
        return None;
    }
    utc = utc.checked_add(i64::from(age / 1000))?;
    (1_735_689_600..4_102_444_800).contains(&utc).then_some(utc)
}
pub(super) unsafe fn sidecar(record: Ptr, path: *const c_char, cap: usize) {
    // SAFETY: the loan supplies a live progress record and terminated sidecar path.
    unsafe { xp_exchange_sidecar(record, c"KOSync".as_ptr(), path, cap) }
}
pub(super) unsafe fn percentage(record: Ptr) -> f32 {
    // SAFETY: the sleep owner holds the borrowed progress record.
    unsafe { xp_exchange_percentage(record) }
}
pub(super) unsafe fn set_document(record: Ptr, document: *const c_void) {
    // SAFETY: the sleep owner holds both objects until the native copy completes.
    unsafe { xp_exchange_set_document(record, document) }
}
pub(super) fn zone(start: i64) -> i32 {
    xp_history_zone(start)
}
pub(super) fn write_history(buffer: &mut [u8]) -> bool {
    let Some(n) = buffer.len().checked_sub(1) else {
        return false;
    };
    // SAFETY: n excludes the spare leading byte. The native writer is synchronous.
    unsafe { xp_history_write(buffer.as_mut_ptr(), n) }
}

pub(in crate::app) fn digest(path: &[u8]) -> Option<[u8; 16]> {
    let mut id = [0; 16];
    // SAFETY: the native digest writes exactly sixteen bytes and never retains the XPath.
    unsafe { xp_bookmark_digest(crate::app::abi::Text::from_bytes(path), &mut id) }.then_some(id)
}
pub(in crate::app) fn history_filename() -> bool {
    xp_history_filename()
}
