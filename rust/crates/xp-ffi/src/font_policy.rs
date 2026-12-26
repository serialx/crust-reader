// SAFETY(unsafe_code): FontInstaller lends null or a terminated native filename.
//! Borrowed filenames from native upload clients.
use core::ffi::{c_char, CStr};
use xp_core::sdfont::install;

/// # Safety
/// Non-null names must be terminated and live until the predicate returns.
pub(crate) unsafe fn accepts(name: *const c_char, check: impl FnOnce(&[u8]) -> bool) -> bool {
    // SAFETY: short circuit null before borrowing the caller's terminated name.
    !name.is_null() && check(unsafe { CStr::from_ptr(name) }.to_bytes())
}

#[repr(C)]
#[derive(Default)]
pub struct FilenameKinds {
    bitmap: bool,
    vector: bool,
}

/// # Safety
/// FontInstaller lends a terminated name or null for this call.
#[no_mangle]
pub unsafe extern "C" fn xp_font_filename_kinds(name: *const c_char) -> FilenameKinds {
    if name.is_null() {
        return FilenameKinds::default();
    }
    // SAFETY: the non-null native borrow lasts through both predicates.
    let bytes = unsafe { CStr::from_ptr(name) }.to_bytes();
    FilenameKinds {
        bitmap: install::bitmap(bytes),
        vector: install::vector(bytes),
    }
}
