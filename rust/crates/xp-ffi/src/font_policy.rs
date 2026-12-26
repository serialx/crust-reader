// SAFETY(unsafe_code): FontInstaller and settings lend native strings and point-size arrays.
//! Borrowed names and size lists from native settings and upload clients.
use core::ffi::{c_char, CStr};
use xp_core::sdfont::{control, install};

/// # Safety
/// Non-null names must be terminated and live until the predicate returns.
pub(crate) unsafe fn accepts(name: *const c_char, check: impl FnOnce(&[u8]) -> bool) -> bool {
    // SAFETY: short circuit null before borrowing the caller's terminated name.
    !name.is_null() && check(unsafe { CStr::from_ptr(name) }.to_bytes())
}

#[repr(C)]
#[derive(Default)]
pub struct NameKinds {
    family: bool,
    bitmap: bool,
    vector: bool,
}

/// # Safety
/// FontInstaller lends a terminated name or null for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_name_kinds(name: *const c_char) -> NameKinds {
    if name.is_null() {
        return NameKinds::default();
    }
    // SAFETY: the non-null native borrow lasts through all three predicates.
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    NameKinds {
        family: install::family(bytes),
        bitmap: install::bitmap(bytes),
        vector: install::vector(bytes),
    }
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
