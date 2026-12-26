//! The Home variant owns both C++ strings until cache selection returns.
use core::ffi::{c_char, CStr};
use xp_core::book::cache_key;

extern "C" {
    fn xp_native_epub_exists(path: *const c_char) -> bool;
    fn xp_native_epub_clear_sections(path: *const c_char) -> bool;
    fn xp_native_epub_move(from: *const c_char, to: *const c_char) -> bool;
}

fn exists(path: &CStr) -> bool {
    // SAFETY: Storage borrows this terminated name synchronously.
    unsafe { xp_native_epub_exists(path.as_ptr()) }
}
fn clear_sections(path: &CStr) -> Result<bool, core::convert::Infallible> {
    // SAFETY: the leaf copies the terminated path and retains no pointer.
    Ok(unsafe { xp_native_epub_clear_sections(path.as_ptr()) })
}
fn rename(from: &CStr, to: &CStr) -> bool {
    // SAFETY: both strings live through the synchronous rename and log.
    unsafe { xp_native_epub_move(from.as_ptr(), to.as_ptr()) }
}

/// # Safety
/// C++ owns both terminated names for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_book_use_current(
    current: *const c_char,
    legacy: *const c_char,
    identified: bool,
) -> bool {
    // SAFETY: Epub::findCachePath keeps both strings alive and unchanged.
    let (current, legacy) = unsafe { (CStr::from_ptr(current), CStr::from_ptr(legacy)) };
    let Ok(selected) =
        cache_key::use_current(current, legacy, identified, exists, clear_sections, rename);
    selected
}

/// # Safety
/// The output points to one exclusive key buffer.
#[no_mangle]
pub unsafe extern "C" fn xp_book_cache_name(
    hash: u64,
    size: u64,
    time: u32,
    legacy: bool,
    output: *mut [u8; cache_key::IDENTIFIED_MAX],
) -> usize {
    // SAFETY: the caller supplies an initialized stack array of IDENTIFIED_MAX bytes.
    let out = unsafe { &mut *output };
    if legacy {
        let mut key = [0; cache_key::MAX_LEN];
        let name = cache_key::key(hash, false, &mut key);
        out[..name.len()].copy_from_slice(name);
        return name.len();
    }
    let len = cache_key::identified(hash, (size, time), out).len();
    out.copy_within(cache_key::IDENTIFIED_MAX - len.., 0);
    len
}
