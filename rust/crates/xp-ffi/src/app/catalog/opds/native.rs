//! Licence bindings and the OPDS browser’s native logging and details services.
use super::Text as Label;
use core::{
    ffi::{c_char, c_void, CStr},
    marker::PhantomData,
};

#[repr(C)]
pub(super) struct Physical {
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

/// The remaining log slots belong to licensing and device enrolment.
#[repr(u32)]
#[derive(Clone, Copy)]
pub(super) enum Log {
    LicenseFailed = 5,
    Fulfill = 6,
    UnlockFailed = 7,
    Keygen = 12,
    Enroll = 13,
    Identity = 14,
    Enrolled = 15,
    WrapFailed = 18,
}

pub(super) fn log(event: Log, a: *const c_char, b: *const c_char, n: i32) {
    unsafe { (XP_OPDS_BROWSER.log)(event as u32, a, b, n) }
}

/// A synchronous log argument. The two constructors preserve the native
/// convention of passing null for an empty label and a pointer for a CStr.
#[repr(transparent)]
struct LogArg<'a>(*const c_char, PhantomData<&'a CStr>);

impl<'a> From<&'a Label> for LogArg<'a> {
    fn from(label: &'a Label) -> Self {
        Self(super::c(label), PhantomData)
    }
}

impl<'a> From<&'a CStr> for LogArg<'a> {
    fn from(name: &'a CStr) -> Self {
        Self(name.as_ptr(), PhantomData)
    }
}

// SAFETY: all log arguments are borrowed through the call and never retained.
unsafe extern "C" {
    safe fn xp_opds_version() -> *const c_char;
    pub(super) safe fn xp_opds_cover_taken() -> bool;
    pub(super) safe fn xp_opds_truncated();
    pub(super) safe fn xp_opds_not_epub(magic: u32);
    pub(super) safe fn xp_opds_details_memory();
    pub(super) safe fn xp_opds_cover_heap();
    pub(super) safe fn xp_opds_cover_failed(code: i32);
    safe fn xp_opds_mkdir_failed(folder: LogArg<'_>);
    safe fn xp_opds_downloading(url: LogArg<'_>, path: LogArg<'_>);
    safe fn xp_opds_move_failed(path: LogArg<'_>);
    safe fn xp_opds_tokens_failed(url: LogArg<'_>);
    safe fn xp_opds_cache_failed(path: LogArg<'_>);
    safe fn xp_opds_cache_checked(path: LogArg<'_>);
}

pub(super) fn implicit_version() -> Option<&'static [u8]> {
    let version = xp_opds_version();
    (!version.is_null()).then(|| bytes(version))
}

pub(super) fn mkdir_failed(folder: &CStr) {
    xp_opds_mkdir_failed(folder.into())
}

pub(super) fn downloading(url: &Label, path: &Label) {
    xp_opds_downloading(url.into(), path.into())
}

pub(super) fn move_failed(text: &Label) {
    xp_opds_move_failed(text.into())
}

pub(super) fn tokens_failed(text: &Label) {
    xp_opds_tokens_failed(text.into())
}

pub(super) fn cache_failed(text: &Label) {
    xp_opds_cache_failed(text.into())
}

pub(super) fn cache_checked(text: &Label) {
    xp_opds_cache_checked(text.into())
}
