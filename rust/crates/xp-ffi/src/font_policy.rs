//! Borrowed names and size lists from native settings and upload clients.
use core::ffi::{c_char, CStr};
use xp_core::sdfont::{control, install};

/// # Safety
/// Non-null names must be terminated and live until the predicate returns.
pub(crate) unsafe fn accepts(name: *const c_char, check: impl FnOnce(&[u8]) -> bool) -> bool {
    // SAFETY: short circuit null before borrowing the caller's terminated name.
    !name.is_null() && check(unsafe { CStr::from_ptr(name) }.to_bytes())
}

/// # Safety
/// FontInstaller lends a terminated name or null for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_family_valid(name: *const c_char) -> bool {
    // SAFETY: the native borrow lasts through the predicate.
    unsafe { accepts(name, install::family) }
}

/// # Safety
/// FontInstaller lends a terminated filename or null for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_bitmap_valid(name: *const c_char) -> bool {
    // SAFETY: the native borrow lasts through the predicate.
    unsafe { accepts(name, install::bitmap) }
}

/// # Safety
/// FontInstaller lends a terminated filename or null for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_vector_valid(name: *const c_char) -> bool {
    // SAFETY: the native borrow lasts through the predicate.
    unsafe { accepts(name, install::vector) }
}

/// # Safety
/// A non-null list contains count readable point sizes until return.
#[no_mangle]
pub unsafe extern "C" fn xp_font_snap(sizes: *const u8, count: usize, points: u8) -> u8 {
    if sizes.is_null() || count > isize::MAX as usize {
        return points;
    }
    // SAFETY: checked non-null and addressable. The caller lends count bytes.
    control::snap(unsafe { core::slice::from_raw_parts(sizes, count) }, points)
}

#[no_mangle]
pub extern "C" fn xp_font_ui_supported(vector: bool, vectors_enabled: bool, mask: u32) -> bool {
    if vector {
        return vectors_enabled;
    }
    control::UI_POINTS
        .iter()
        .all(|&size| mask & (1 << size) != 0)
}
