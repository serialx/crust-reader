// The release transport and JSON probes use these borrowing C entry points.
use super::abi;
#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_upload(
    output: *mut u8,
    capacity: usize,
    row: &Record,
    text: abi::Text,
    deleted: bool,
) -> usize {
    // SAFETY: the host fixture lends disjoint text and output spans for the call.
    unsafe {
        let Some(text) = text.bytes() else {
            return 0;
        };
        upload(
            core::slice::from_raw_parts_mut(output, capacity),
            row,
            text,
            deleted,
        )
    }
}
#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_ack(input: abi::Text, upload: bool) -> bool {
    // SAFETY: the fixture owns the response until the next call.
    unsafe { input.bytes() }.is_some_and(|bytes| ack(bytes, upload))
}
#[no_mangle]
pub(super) unsafe extern "C" fn xp_clipping_json_page(
    input: abi::Text,
    cursor: &mut u64,
    more: &mut bool,
) -> bool {
    // SAFETY: the fixture owns the response until the next call.
    unsafe { input.bytes() }.is_some_and(|bytes| page(bytes, cursor, more))
}
