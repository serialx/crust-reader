// SAFETY(unsafe_code): Synchronous HAL calls borrow path spans and C strings for the duration of cleanup.
//! Resolve cache names before unlinking the source in the caller.
use super::card::{Card, Name};
use core::ffi::CStr;
unsafe extern "C" {
    fn xp_book_sleep_changed(path: *const u8, len: usize);
    safe fn xp_book_remove_dir(path: Name) -> bool;
    safe fn xp_book_cache_failure(prefix: Name, path: Name);
    safe fn xp_book_cache_checked(path: Name);
}
pub(crate) fn clear(path: &CStr, cache: &CStr, deleted: bool) {
    let card = Card::<0>::new();
    if card.exists(cache.to_bytes_with_nul()) && !xp_book_remove_dir(cache.into()) {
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
pub(crate) fn sleep_image_changed(path: &[u8]) {
    // SAFETY: The native plugin and Rust use the same invalidator. No pointer is retained.
    unsafe { xp_book_sleep_changed(path.as_ptr(), path.len()) }
}
