// SAFETY(unsafe_code): Arduino String lives in an aligned placement slot and native logging borrows raw spans.
//! Arduino String storage is address-sensitive. It is constructed only after
//! the caller has placed the slot, and cannot leave the callback.
use super::{bytes, Bytes};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

unsafe extern "C" {
    safe fn xp_recent_mutex(acquire: bool);
    fn xp_recent_exists(path: *const c_char) -> bool;
    safe fn xp_recent_init(p: &mut Document);
    safe fn xp_recent_destroy(p: &mut Document);
    safe fn xp_recent_read(p: &mut Document) -> Bytes;
    pub(super) fn xp_recent_append(p: *mut c_void, data: *const u8, n: usize) -> bool;
    safe fn xp_recent_mkdir();
    safe fn xp_recent_write(p: &Document) -> bool;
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
    unsafe { xp_recent_exists(path.as_ptr()) }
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

// The closure cannot move the slot. Native code observes its address only
// for this scope. The static_assert in RecentPhysical.cpp checks the ABI.
#[repr(transparent)]
pub(super) struct Document(MaybeUninit<[usize; 8]>);
impl Document {
    pub(super) fn with<T>(f: impl FnOnce(&mut Document) -> T) -> T {
        let mut doc = Document(MaybeUninit::uninit());
        xp_recent_init(&mut doc);
        f(&mut doc)
    }
    pub(super) fn raw(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
    pub(super) fn read(&mut self) -> Bytes {
        xp_recent_read(self)
    }
    pub(super) fn mkdir(&self) {
        xp_recent_mkdir()
    }
    pub(super) fn write(&self) -> bool {
        xp_recent_write(self)
    }
}
impl Drop for Document {
    fn drop(&mut self) {
        xp_recent_destroy(self)
    }
}
