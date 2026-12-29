// SAFETY(unsafe_code): Synchronous HAL calls borrow path spans and C strings for the duration of cleanup.
//! Resolve cache names before unlinking the source in the caller.
use super::card::{Card, Name};
use core::ffi::CStr;
unsafe extern "C" {
    safe fn xp_book_remove_dir(path: Name) -> bool;
    safe fn xp_book_cache_failure(prefix: Name, path: Name);
    safe fn xp_book_cache_checked(path: Name);
}
pub(crate) fn remove_tree(path: &CStr) -> bool {
    xp_book_remove_dir(path.into())
}

pub(crate) fn clear(path: &CStr, cache: &CStr, deleted: bool) {
    let card = Card::<0>::new();
    if card.exists(cache.to_bytes_with_nul()) && !remove_tree(cache) {
        let prefix = if deleted {
            c"Failed to clear cache after deleting book: "
        } else {
            c"Failed to clear cache: "
        };
        xp_book_cache_failure(prefix.into(), cache.into());
    }
    if !deleted {
        xp_book_cache_checked(path.into());
    }
}
pub(crate) fn sleep_image_changed(mut path: &[u8]) {
    // Match the first NUL used by the native file operations.
    if let Some(end) = path.iter().position(|&b| b == 0) {
        path = &path[..end];
    }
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
