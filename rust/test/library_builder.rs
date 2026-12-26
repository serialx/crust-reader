// SAFETY(unsafe_code): Host card comparisons lend metadata strings and writable statistics from C++.
use super::super::{builder, bytes};
use super::{ptr, BookMetadata};

unsafe extern "C" {
    fn xp_test_card_metadata(
        path: *const u8,
        title: *mut *const u8,
        n: *mut usize,
        author: *mut *const u8,
        m: *mut usize,
    ) -> bool;
}

pub(super) fn metadata(path: &[u8]) -> Result<Option<BookMetadata>, ()> {
    let (mut title, mut author) = (ptr::null(), ptr::null());
    let (mut title_len, mut author_len) = (0, 0);
    // SAFETY: The synthetic index fixtures lend both strings until the next lookup.
    unsafe {
        if !xp_test_card_metadata(
            path.as_ptr(),
            &mut title,
            &mut title_len,
            &mut author,
            &mut author_len,
        ) {
            return Ok(None);
        }
        BookMetadata::copy(bytes(title, title_len), bytes(author, author_len))
            .map(Some)
            .ok_or(())
    }
}
/// # Safety
/// The host passes a terminated root and exclusive storage for the result.
#[no_mangle]
pub unsafe extern "C" fn xp_test_card_build(
    root: *const u8,
    n: usize,
    stats: &mut builder::Stats,
    metadata: bool,
) -> bool {
    // SAFETY: The C++ fixture passes strlen(root)+1 initialized bytes.
    builder::rebuild(bytes(root, n), stats, metadata)
}
#[no_mangle]
pub extern "C" fn xp_test_card_dirty(mark: bool) -> bool {
    if mark {
        builder::mark_dirty();
        true
    } else {
        builder::dirty()
    }
}
