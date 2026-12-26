// SAFETY(unsafe_code): Native logging borrows counted spans and Storage reads terminated paths.
use super::{bytes, xp_store_exists, Bytes};
use core::ffi::{c_char, CStr};

unsafe extern "C" {
    safe fn xp_recent_mutex(acquire: bool);
    fn xp_recent_error(tag: *const c_char, message: *const c_char, tail: Bytes);
    safe fn xp_recent_loaded(n: usize);
    safe fn xp_recent_oom(n: usize);
}

pub(super) struct Lock(());
impl Lock {
    pub(super) fn acquire() -> Self {
        xp_recent_mutex(true);
        Self(())
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        xp_recent_mutex(false)
    }
}
pub(super) fn exists(path: &CStr) -> bool {
    // SAFETY: Storage only reads this terminated path during the call.
    unsafe { xp_store_exists(path.as_ptr()) }
}
pub(super) fn loaded(n: usize) {
    xp_recent_loaded(n)
}
pub(super) fn oom(n: usize) {
    xp_recent_oom(n)
}
pub(super) fn error(tag: &CStr, message: &CStr, tail: &[u8]) {
    // SAFETY: Both strings and the counted suffix are borrowed through logging.
    unsafe { xp_recent_error(tag.as_ptr(), message.as_ptr(), bytes(tail)) }
}
