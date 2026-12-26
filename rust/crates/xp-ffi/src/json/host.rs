//! Raw-source compatibility for the C++ JSON harness.
use super::*;
use core::slice;

#[no_mangle]
pub extern "C" fn xp_json_document(source: &Source, depth: u32, root: &mut Span) -> bool {
    document(&source.reader(), depth, root)
}

#[no_mangle]
pub unsafe extern "C" fn xp_json_member(
    source: &Source,
    object: Span,
    key: *const u8,
    len: usize,
    out: &mut Span,
) -> bool {
    // SAFETY: the C++ caller lends the key for this query.
    member(
        &source.reader(),
        object,
        slice::from_raw_parts(key, len),
        out,
    )
}

#[no_mangle]
pub extern "C" fn xp_json_element(
    source: &Source,
    array: Span,
    cursor: &mut usize,
    out: &mut Span,
) -> bool {
    element(&source.reader(), array, cursor, out)
}

#[no_mangle]
pub unsafe extern "C" fn xp_json_cstring(
    source: &Source,
    string: Span,
    dest: *mut u8,
    cap: usize,
    length: &mut usize,
) -> bool {
    // SAFETY: the C++ caller lends cap writable bytes or requests a length only.
    let out = (!dest.is_null()).then(|| slice::from_raw_parts_mut(dest, cap));
    cstring(&source.reader(), string, out, length)
}
