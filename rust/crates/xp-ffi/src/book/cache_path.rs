// SAFETY(unsafe_code): Home lends terminated strings to synchronous native storage calls.
//! The Home variant owns both C++ strings until cache selection returns.
use core::{
    ffi::{c_char, CStr},
    ptr::NonNull,
};
use xp_core::book::cache_key;

#[repr(C)]
struct NativeName {
    _private: [u8; 0],
}

extern "C" {
    fn xp_native_epub_name(output: *mut NativeName, key: *const u8, length: usize)
        -> *const c_char;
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

/// One native output string lent by Home.
#[repr(transparent)]
pub struct Path(NonNull<NativeName>);

impl Path {
    fn assign(&mut self, key: &[u8]) -> &CStr {
        // SAFETY: Home lends this string exclusively. The leaf copies key before
        // returning its terminated path, valid until the next mutation or drop.
        unsafe {
            CStr::from_ptr(xp_native_epub_name(
                self.0.as_ptr(),
                key.as_ptr(),
                key.len(),
            ))
        }
    }
}

pub(super) fn use_current(
    mut current: Path,
    mut legacy: Path,
    hash: u64,
    identity: (u64, u32),
    identified: bool,
) -> bool {
    let current = current.assign(cache_key::identified(
        hash,
        identity,
        &mut [0; cache_key::IDENTIFIED_MAX],
    ));
    let legacy = legacy.assign(cache_key::key(hash, false, &mut [0; cache_key::MAX_LEN]));
    let Ok(selected) =
        cache_key::use_current(current, legacy, identified, exists, clear_sections, rename);
    selected
}
