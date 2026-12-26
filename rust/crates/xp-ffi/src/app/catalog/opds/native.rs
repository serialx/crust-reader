//! Licence bindings and the OPDS browser’s native logging and details services.
use super::Text as Label;
use core::ffi::{c_char, CStr};
#[cfg(not(target_os = "none"))]
use core::marker::PhantomData;

#[repr(C)]
pub(super) struct Physical {
    /// lcpUserKey (SHA-256 of the passphrase) with the wolfSSL primitive.
    pub user_key: unsafe extern "C" fn(*const u8, usize, *mut u8),
    /// x25519MakeKey into private[32] and public[32]; nonzero on success.
    pub keygen: unsafe extern "C" fn(*mut u8) -> usize,
    /// lcpUnwrapContentKey(private, epk, iv, ct, tag, out).
    pub unwrap: unsafe extern "C" fn(*const u8, *const u8, *mut u8) -> bool,
    pub fulfill_url: *const c_char,
    pub unlock_url: *const c_char,
    pub enroll_url: *const c_char,
    pub release_key: *const c_char,
    #[cfg(not(target_os = "none"))]
    pub log: unsafe extern "C" fn(u32, *const c_char, *const c_char, i32),
}
// The table holds only constant pointers to static strings.
unsafe impl Sync for Physical {}

extern "C" {
    pub(super) static XP_OPDS_BROWSER: Physical;
}

pub(super) fn bytes(s: *const c_char) -> &'static [u8] {
    if s.is_null() {
        &[]
    } else {
        unsafe { CStr::from_ptr(s) }.to_bytes()
    }
}

#[cfg(target_os = "none")]
pub(super) use crate::net_log::{
    cover_failed as xp_opds_cover_failed, cover_heap as xp_opds_cover_heap,
    details_memory as xp_opds_details_memory, license as log, not_epub as xp_opds_not_epub,
    truncated as xp_opds_truncated, OpdsEvent as Log,
};

#[cfg(not(target_os = "none"))]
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

#[cfg(not(target_os = "none"))]
pub(super) fn log(event: Log, a: *const c_char, b: *const c_char, n: i32) {
    unsafe { (XP_OPDS_BROWSER.log)(event as u32, a, b, n) }
}

/// A synchronous log argument. The two constructors preserve the native
/// convention of passing null for an empty label and a pointer for a CStr.
#[cfg(not(target_os = "none"))]
#[repr(transparent)]
struct LogArg<'a>(*const c_char, PhantomData<&'a CStr>);

#[cfg(not(target_os = "none"))]
impl<'a> From<&'a Label> for LogArg<'a> {
    fn from(label: &'a Label) -> Self {
        Self(super::c(label), PhantomData)
    }
}

#[cfg(not(target_os = "none"))]
impl<'a> From<&'a CStr> for LogArg<'a> {
    fn from(name: &'a CStr) -> Self {
        Self(name.as_ptr(), PhantomData)
    }
}

// SAFETY: all log arguments are borrowed through the call and never retained.
unsafe extern "C" {
    safe fn xp_opds_version() -> *const c_char;
    pub(super) safe fn xp_opds_cover_taken() -> bool;
    #[cfg(not(target_os = "none"))]
    pub(super) safe fn xp_opds_truncated();
    #[cfg(not(target_os = "none"))]
    pub(super) safe fn xp_opds_not_epub(magic: u32);
    #[cfg(not(target_os = "none"))]
    pub(super) safe fn xp_opds_details_memory();
    #[cfg(not(target_os = "none"))]
    pub(super) safe fn xp_opds_cover_heap();
    #[cfg(not(target_os = "none"))]
    pub(super) safe fn xp_opds_cover_failed(code: i32);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_mkdir_failed(folder: LogArg<'_>);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_downloading(url: LogArg<'_>, path: LogArg<'_>);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_move_failed(path: LogArg<'_>);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_tokens_failed(url: LogArg<'_>);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_cache_failed(path: LogArg<'_>);
    #[cfg(not(target_os = "none"))]
    safe fn xp_opds_cache_checked(path: LogArg<'_>);
}

pub(super) fn implicit_version() -> Option<&'static [u8]> {
    let version = xp_opds_version();
    (!version.is_null()).then(|| bytes(version))
}

pub(super) fn mkdir_failed(folder: &CStr) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::mkdir_failed(folder.as_ptr())
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_mkdir_failed(folder.into())
}

pub(super) fn downloading(url: &Label, path: &Label) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::downloading(super::c(url), super::c(path))
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_downloading(url.into(), path.into())
}

pub(super) fn move_failed(text: &Label) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::move_failed(super::c(text))
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_move_failed(text.into())
}

pub(super) fn tokens_failed(text: &Label) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::tokens_failed(super::c(text))
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_tokens_failed(text.into())
}

pub(super) fn cache_failed(text: &Label) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::cache_failed(super::c(text))
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_cache_failed(text.into())
}

pub(super) fn cache_checked(text: &Label) {
    #[cfg(target_os = "none")]
    {
        crate::net_log::cache_checked(super::c(text))
    }
    #[cfg(not(target_os = "none"))]
    xp_opds_cache_checked(text.into())
}
