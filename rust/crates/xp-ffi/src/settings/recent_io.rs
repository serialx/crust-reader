//! Arduino String storage is address-sensitive. It is constructed only after
//! the caller has placed the slot, and cannot leave the callback.
use super::{bytes, Bytes, PATH};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
};

unsafe extern "C" {
    safe fn xp_recent_mutex(acquire: bool);
    fn xp_recent_exists(path: *const c_char) -> bool;
    fn xp_recent_init(p: *mut c_void);
    fn xp_recent_destroy(p: *mut c_void);
    fn xp_recent_read(p: *mut c_void, path: *const c_char) -> Bytes;
    pub(super) fn xp_recent_append(p: *mut c_void, data: *const u8, n: usize) -> bool;
    fn xp_recent_mkdir(path: *const c_char);
    fn xp_recent_write(p: *mut c_void, path: *const c_char) -> bool;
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

pub(super) struct Document<'a>(&'a mut MaybeUninit<[usize; 8]>);
impl Document<'_> {
    pub(super) fn with<T>(f: impl FnOnce(&mut Document<'_>) -> T) -> T {
        let mut slot = MaybeUninit::uninit();
        let mut doc = Document(&mut slot);
        // SAFETY: RecentPhysical.cpp checks slot size and alignment. Drop destroys it in place.
        unsafe { xp_recent_init(doc.raw()) };
        f(&mut doc)
    }
    pub(super) fn raw(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
    pub(super) fn read(&mut self) -> Bytes {
        // SAFETY: Returned span is consumed before this String changes or drops.
        unsafe { xp_recent_read(self.raw(), PATH.as_ptr()) }
    }
    pub(super) fn mkdir(&self) {
        // SAFETY: The cache root is static and terminated.
        unsafe { xp_recent_mkdir(c"/.crosspoint".as_ptr()) }
    }
    pub(super) fn write(&mut self) -> bool {
        // SAFETY: The String and path remain live until the write completes.
        unsafe { xp_recent_write(self.raw(), PATH.as_ptr()) }
    }
}
impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: Only with() constructs a Document, with a live, stationary String.
        unsafe { xp_recent_destroy(self.raw()) }
    }
}
