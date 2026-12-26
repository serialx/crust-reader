#![allow(unsafe_code)]
// SAFETY(unsafe_code): The native parity probe lends text and line arrays for the duration of the call.
use super::{definition_physical::SelectionView, definition_runs};

/// # Safety
/// The host probe supplies live line and text spans and disjoint output storage.
#[no_mangle]
unsafe extern "C" fn xp_test_dictionary_band(
    view: SelectionView,
    page: i32,
    height: i32,
    out: &mut [u8; 8192],
) -> usize {
    // SAFETY: the probe retains the source string until encoding returns.
    let text = unsafe { view.text.bytes() }.unwrap_or_default();
    let lines = if view.count == 0 {
        &[][..]
    } else {
        // SAFETY: the probe retains view.count initialized rows in its line vector.
        unsafe { core::slice::from_raw_parts(view.lines, view.count) }
    };
    let Ok(encoded) = definition_runs::encode(text, lines, view.per_page, page, || height) else {
        return 0;
    };
    let Some(dst) = out.get_mut(..encoded.len()) else {
        return 0;
    };
    dst.copy_from_slice(&encoded);
    encoded.len()
}
