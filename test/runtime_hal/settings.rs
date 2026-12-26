//! These host fixtures never access device storage.

pub(crate) fn xp_secret_lock() {
    unreachable!()
}
pub(crate) fn xp_secret_unlock() {
    unreachable!()
}
pub(crate) fn xp_secret_open(_: &mut u32) -> bool {
    unreachable!()
}
pub(crate) fn xp_secret_read(_: u32, _: &mut [u8; 32], _: &mut usize) -> u8 {
    unreachable!()
}
pub(crate) fn xp_secret_random(_: &mut [u8; 32]) {
    unreachable!()
}
pub(crate) fn xp_secret_write(_: u32, _: &[u8; 32]) -> bool {
    unreachable!()
}
pub(crate) fn xp_secret_commit(_: u32) -> bool {
    unreachable!()
}
pub(crate) fn xp_secret_close(_: u32) {
    unreachable!()
}
pub(crate) fn xp_secret_unavailable() {
    unreachable!()
}
