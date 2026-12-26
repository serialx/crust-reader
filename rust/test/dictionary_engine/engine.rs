// SAFETY(unsafe_code): C++ capacity probes supply the file descriptors and initialized scratch spans.
use super::{clean_bounds, scan, File, Scan};
use core::slice;

/// # Safety
/// Scratch is writable through buffer_bytes and disjoint from the output.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_scan(
    src: &File,
    out: &File,
    magic: u32,
    suffix: u32,
    buffer: *mut u8,
    buffer_bytes: usize,
    result: &mut Scan,
) -> u8 {
    // SAFETY: the capacity probe owns the scratch bytes until scan returns.
    let scratch = unsafe { slice::from_raw_parts_mut(buffer, buffer_bytes) };
    scan(src, out, magic, suffix, scratch, || {}, result)
}

/// # Safety
/// Host oracle lends writable input and disjoint output offsets.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_clean_bounds(
    data: *mut u8,
    len: usize,
    start: &mut usize,
    end: &mut usize,
) {
    // SAFETY: the caller lends its initialized word for this call.
    let word = unsafe { slice::from_raw_parts_mut(data, len) };
    (*start, *end) = clean_bounds(word);
}

// Compare the Rust plain-text path against the native vocabulary converter.
use xp_ui::dictionary::plain;

/// # Safety
/// The C++ parity probe lends the remaining bytes of its source string.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_tag_start(data: *const u8, len: usize) -> bool {
    // SAFETY: the view is read-only and valid for this call.
    plain::tag_start(unsafe { super::super::bytes(data, len) })
}

/// # Safety
/// The source view ends at the caller's exclusive scan limit.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_tag_end(data: *const u8, len: usize) -> usize {
    // SAFETY: the view is read-only and valid for this call.
    plain::tag_end(unsafe { super::super::bytes(data, len) }).unwrap_or(usize::MAX)
}

/// # Safety
/// The caller exclusively lends len initialized bytes for in-place conversion.
#[no_mangle]
unsafe extern "C" fn xp_dictionary_plain(data: *mut u8, len: usize, marker: u8) -> usize {
    if len == 0 {
        return 0;
    }
    // SAFETY: the native string remains exclusively borrowed until compaction returns.
    let text = unsafe { core::slice::from_raw_parts_mut(data, len) };
    plain::compact_marked(text, marker, |entity| {
        crate::book_policy::entity(entity).map(core::ffi::CStr::to_bytes)
    })
}
