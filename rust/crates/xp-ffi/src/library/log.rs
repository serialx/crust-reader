//! CLX1 diagnostics. Literal messages are borrowed. The logging macros own
//! the verbosity gates and numeric formatting on the device.
use super::{builder::Stats, card::terminated};
use core::ffi::{c_char, CStr};

unsafe extern "C" {
    fn xp_card_error(text: *const c_char);
    fn xp_card_number(prefix: *const c_char, value: u32, suffix: *const c_char);
    fn xp_card_info(text: *const c_char, tail: *const c_char);
    fn xp_card_debug(phase: *const c_char, ms: u32);
    fn xp_card_sort(order: *const c_char, bytes: u32);
    fn xp_card_missing(path: *const c_char);
    fn xp_card_stage_failed(path: *const c_char);
    safe fn xp_card_short(got: u32, need: u32);
    safe fn xp_card_unsorted(n: u32);
    safe fn xp_card_incomplete(failed: bool, closed: bool, written: u32, expected: u32);
    safe fn xp_card_unchanged(reused: u32, parsed: u32, ms: u32);
    safe fn xp_card_summary(stats: &Stats);
}
pub(super) fn summary(stats: &Stats) {
    xp_card_summary(stats)
}
pub(super) fn unchanged(stats: &Stats) {
    xp_card_unchanged(stats.reused.into(), stats.parsed.into(), stats.walk_ms)
}
pub(super) fn incomplete(failed: bool, closed: bool, written: u32, expected: u32) {
    xp_card_incomplete(failed, closed, written, expected)
}
pub(super) fn short(got: u32, need: u32) {
    xp_card_short(got, need)
}
pub(super) fn unsorted(n: u32) {
    xp_card_unsorted(n)
}
pub(super) fn error(text: &CStr) {
    // SAFETY: The log call borrows a terminated literal.
    unsafe { xp_card_error(text.as_ptr()) }
}
pub(super) fn number(prefix: &CStr, n: u32, suffix: &CStr) {
    // SAFETY: Both parts are terminated and live through return.
    unsafe { xp_card_number(prefix.as_ptr(), n, suffix.as_ptr()) }
}
pub(super) fn info(prefix: &CStr, tail: &CStr) {
    // SAFETY: Both strings are borrowed for one line.
    unsafe { xp_card_info(prefix.as_ptr(), tail.as_ptr()) }
}
pub(super) fn phase(name: &CStr, ms: u32) {
    // SAFETY: Phase is a terminated literal.
    unsafe { xp_card_debug(name.as_ptr(), ms) }
}
pub(super) fn sort(order: &CStr, bytes: u32) {
    // SAFETY: Order is a terminated literal.
    unsafe { xp_card_sort(order.as_ptr(), bytes) }
}
pub(super) fn missing(path: &[u8]) {
    // SAFETY: The path is terminated and borrowed through return.
    unsafe { xp_card_missing(terminated(path).as_ptr()) }
}
pub(super) fn stage_failed(path: &[u8]) {
    // SAFETY: The path is terminated and borrowed through return.
    unsafe { xp_card_stage_failed(terminated(path).as_ptr()) }
}
pub(super) fn validity(code: u8) -> &'static CStr {
    match code {
        0 => c"ok",
        1 => c"bad magic",
        2 => c"unknown format version",
        3 => c"stale fold version",
        4 => c"size mismatch (truncated?)",
        5 => c"book count out of range",
        6 => c"section offsets inconsistent",
        _ => c"unknown",
    }
}
#[no_mangle]
pub extern "C" fn xp_clix_validity(code: u8) -> *const c_char {
    validity(code).as_ptr()
}
