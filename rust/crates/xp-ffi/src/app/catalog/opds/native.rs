//! Native leaves of the OPDS browser. Each one is SD, settings, SDK crypto
//! or log code that reaches no Rust export and takes no callback.
use crate::library::builder::LibraryIo;
use core::ffi::{c_char, c_void, CStr};

#[repr(C)]
pub(super) struct Physical {
    pub exists: unsafe extern "C" fn(*const c_char) -> bool,
    pub mkdir: unsafe extern "C" fn(*const c_char) -> bool,
    pub ensure_directory: unsafe extern "C" fn(*const c_char) -> bool,
    pub remove: unsafe extern "C" fn(*const c_char) -> bool,
    pub remove_directory: unsafe extern "C" fn(*const c_char) -> bool,
    pub replace: unsafe extern "C" fn(*const c_char, *const c_char) -> bool,
    /// Opens the file for read with origin "OPDS" and copies its first four
    /// bytes. Leaves the buffer unchanged when the file does not open.
    pub magic: unsafe extern "C" fn(*const c_char, *mut u8),
    /// library::dirtyServices: construct (dirty non-null) or destroy.
    pub library: unsafe extern "C" fn(*mut c_void, *mut *mut u8) -> *const LibraryIo,
    /// Constructs an LcpLicense in the block and parses the document.
    pub license: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> bool,
    /// 0 provider, 1 hint.
    pub license_field: unsafe extern "C" fn(*const c_void, u32) -> Text,
    pub license_drop: unsafe extern "C" fn(*mut c_void),
    /// lcpUserKey (SHA-256 of the passphrase) with the wolfSSL primitive.
    pub user_key: unsafe extern "C" fn(*const u8, usize, *mut u8),
    /// x25519MakeKey into private[32] and public[32]; nonzero on success.
    pub keygen: unsafe extern "C" fn(*mut u8) -> usize,
    /// Arduino base64::encode, NUL-terminated, at most capacity bytes.
    pub encode: unsafe extern "C" fn(*const u8, usize, *mut u8, usize) -> usize,
    /// freeink::content::base64Decode.
    pub decode: unsafe extern "C" fn(*const u8, usize, *mut u8, usize) -> i32,
    /// lcpUnwrapContentKey(private, epk, iv, ct, tag, out).
    pub unwrap: unsafe extern "C" fn(*const u8, *const u8, *mut u8) -> bool,
    pub fulfill_url: *const c_char,
    pub unlock_url: *const c_char,
    pub enroll_url: *const c_char,
    pub release_key: *const c_char,
    /// CROSSPOINT_VERSION; null without wolfSSL (no implicit sign-in).
    pub implicit_version: *const c_char,
    /// Releases the temporary X3 cover kept for the details page. True
    /// when the page took the file (the path was moved out), so the
    /// browser must not delete it.
    pub cover_taken: unsafe extern "C" fn() -> bool,
    pub log: unsafe extern "C" fn(u32, *const c_char, *const c_char, i32),
}
// The table holds only constant pointers to static strings.
unsafe impl Sync for Physical {}

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Text {
    pub data: *const u8,
    pub len: usize,
}
impl Text {
    pub unsafe fn slice<'a>(self) -> &'a [u8] {
        if self.len == 0 {
            &[]
        } else {
            core::slice::from_raw_parts(self.data, self.len)
        }
    }
}

extern "C" {
    pub(super) static XP_OPDS_BROWSER: Physical;
}

/// LcpLicense is seven std::string fields; the native side checks the bound.
pub(super) const LICENSE_WORDS: usize = 48;

pub(super) fn bytes(s: *const c_char) -> &'static [u8] {
    if s.is_null() {
        &[]
    } else {
        unsafe { CStr::from_ptr(s) }.to_bytes()
    }
}

/// Log lines of the native browser and device enrolment, same text.
#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Log {
    Truncated = 0,
    MkdirFailed = 1,
    NotEpub = 2,
    Downloading = 3,
    MoveFailed = 4,
    LicenseFailed = 5,
    Fulfill = 6,
    UnlockFailed = 7,
    DetailsMemory = 8,
    CoverHeap = 9,
    CoverFailed = 10,
    TokensFailed = 11,
    Keygen = 12,
    Enroll = 13,
    Identity = 14,
    Enrolled = 15,
    CacheFailed = 16,
    CacheChecked = 17,
    WrapFailed = 18,
}

pub(super) fn log(event: Log, a: *const c_char, b: *const c_char, n: i32) {
    unsafe { (XP_OPDS_BROWSER.log)(event as u32, a, b, n) }
}
