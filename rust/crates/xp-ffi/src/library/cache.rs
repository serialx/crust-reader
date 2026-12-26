//! Cache cleanup after book mutations. Keep the source lookup before unlink
//! in the caller, and close the enumerated entry before removing its path.
use super::card::Card;
use core::ffi::{c_char, CStr};
unsafe extern "C" {
    fn xp_book_remove_dir(path: *const c_char) -> bool;
    fn xp_book_cache_failure(prefix: *const c_char, path: *const c_char);
    fn xp_book_cache_checked(path: *const c_char);
}
pub(crate) fn clear(path: &CStr, cache: &CStr, deleted: bool) {
    let card = Card::<0>::new();
    // SAFETY: All HAL and log calls borrow the two terminated names only until return.
    unsafe {
        if card.exists(cache.to_bytes_with_nul()) && !xp_book_remove_dir(cache.as_ptr()) {
            let prefix = if deleted {
                c"Failed to clear cache after deleting book: "
            } else {
                c"Failed to clear cache: "
            };
            xp_book_cache_failure(prefix.as_ptr(), cache.as_ptr());
        }
        if !deleted {
            xp_book_cache_checked(path.as_ptr());
        }
    }
}
pub(crate) fn sleep_image_changed(mut path: &[u8]) {
    while path.starts_with(b"//") {
        path = &path[1..];
    }
    if !path.eq_ignore_ascii_case(b"/sleep.bmp")
        && !path
            .get(..7)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"/sleep/"))
        && !path
            .get(..8)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"/.sleep/"))
    {
        return;
    }
    let card = Card::<2>::new();
    let dir = card.open(c"/.crosspoint");
    if !dir.directory() {
        return;
    }
    const PREFIX: &[u8] = b"/.crosspoint/";
    let mut target = [0; 64];
    target[..PREFIX.len()].copy_from_slice(PREFIX);
    loop {
        let mut file = dir.next();
        if !file.valid() {
            break;
        }
        let name = &mut target[PREFIX.len()..];
        name[0] = 0;
        file.name(name);
        file.close();
        let Ok(name) = CStr::from_bytes_until_nul(name) else {
            continue;
        };
        if name.to_bytes().starts_with(b"sleep_") && name.to_bytes().ends_with(b".bmp") {
            card.remove(&target);
        }
    }
}

/// # Safety
/// The plugin provides a live terminated destination.
#[no_mangle]
pub unsafe extern "C" fn sleepImageChanged(path: *const c_char) {
    // SAFETY: The caller owns path for the entire scan.
    sleep_image_changed(unsafe { CStr::from_ptr(path) }.to_bytes());
}

/// # Safety
/// The settings scan lends a terminated name, or null.
#[no_mangle]
pub unsafe extern "C" fn isBookCacheDirectoryName(path: *const c_char) -> bool {
    if path.is_null() {
        return false;
    }
    // SAFETY: A non-null name remains live through this query.
    let name = unsafe { CStr::from_ptr(path) }.to_bytes();
    name.starts_with(b"epub_") || name.starts_with(b"txt_") || name.starts_with(b"xtc_")
}
