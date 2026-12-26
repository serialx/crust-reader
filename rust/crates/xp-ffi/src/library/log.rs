#![forbid(unsafe_code)]
//! CLX1 diagnostics. Literal messages are borrowed. The logging macros own
//! the verbosity gates and numeric formatting on the device.
use super::{
    builder::Stats,
    card::{
        terminated, xp_card_debug, xp_card_error, xp_card_incomplete, xp_card_info,
        xp_card_missing, xp_card_number, xp_card_short, xp_card_sort, xp_card_stage_failed,
        xp_card_summary, xp_card_unchanged, xp_card_unsorted,
    },
};
use core::ffi::CStr;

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
    xp_card_error(text.into())
}
pub(super) fn number(prefix: &CStr, n: u32, suffix: &CStr) {
    xp_card_number(prefix.into(), n, suffix.into())
}
pub(super) fn info(prefix: &CStr, tail: &CStr) {
    xp_card_info(prefix.into(), tail.into())
}
pub(super) fn phase(name: &CStr, ms: u32) {
    xp_card_debug(name.into(), ms)
}
pub(super) fn sort(order: &CStr, bytes: u32) {
    xp_card_sort(order.into(), bytes)
}
pub(super) fn missing(path: &[u8]) {
    xp_card_missing(terminated(path).into())
}
pub(super) fn stage_failed(path: &[u8]) {
    xp_card_stage_failed(terminated(path).into())
}
pub(crate) fn rejected(code: u8) {
    let reason = match code {
        0 => c"ok",
        1 => c"bad magic",
        2 => c"unknown format version",
        3 => c"stale fold version",
        4 => c"size mismatch (truncated?)",
        5 => c"book count out of range",
        6 => c"section offsets inconsistent",
        _ => c"unknown",
    };
    info(c"index rejected: ", reason)
}
