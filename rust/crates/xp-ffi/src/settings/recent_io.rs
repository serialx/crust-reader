// SAFETY(unsafe_code): Native logging borrows counted spans and Storage reads terminated paths.
use super::{bytes, xp_store_exists, Bytes};
use core::ffi::CStr;

unsafe extern "C" {
    safe fn xp_recent_mutex(acquire: bool);
    fn xp_recent_remove_failed(path: Bytes);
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
    if !cfg!(any(
        xp_log_level = "off",
        xp_log_level = "0",
        xp_log_level = "1"
    )) {
        xp_recent_loaded(n)
    }
}
pub(super) fn oom(n: usize) {
    if !cfg!(xp_log_level = "off") {
        xp_recent_oom(n)
    }
}
pub(super) fn remove_failed(path: &[u8]) {
    if !cfg!(xp_log_level = "off") {
        // SAFETY: The logger consumes this counted span before returning.
        unsafe { xp_recent_remove_failed(bytes(path)) }
    }
}
