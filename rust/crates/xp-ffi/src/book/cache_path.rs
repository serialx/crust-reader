// SAFETY(unsafe_code): Home lends terminated strings to synchronous native storage calls.
//! The Home variant owns both C++ strings until cache selection returns.
use core::{
    ffi::{c_char, CStr},
    ptr::NonNull,
};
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

/// A terminated path borrowed from Home. Only the native entry point creates it.
#[repr(transparent)]
pub struct Path(NonNull<c_char>);

impl Path {
    fn name(&self) -> &CStr {
        // SAFETY: Epub::findCachePath keeps the terminated string alive for this call.
        unsafe { CStr::from_ptr(self.0.as_ptr()) }
    }
}

pub(super) fn use_current(current: Path, legacy: Path, identified: bool) -> bool {
    let Ok(selected) = cache_key::use_current(
        current.name(),
        legacy.name(),
        identified,
        exists,
        clear_sections,
        rename,
    );
    selected
}
