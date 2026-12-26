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
