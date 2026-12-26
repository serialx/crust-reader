// SAFETY(unsafe_code): WebPhysical constructs a bounded native string in an exclusive in-place slot.
use super::{Span, Text};
use core::{
    ffi::{c_char, c_void},
    ptr,
};

unsafe extern "C" {
    fn xp_web_manifest(slot: *mut c_void, path: *const c_char, limit: usize) -> Span;
}
#[repr(C, align(8))]
pub(super) struct Buffer([core::mem::MaybeUninit<usize>; 8]);
pub(super) struct Loan<'a>(&'a mut Buffer);
impl Default for Buffer {
    fn default() -> Self {
        Self([core::mem::MaybeUninit::uninit(); 8])
    }
}
impl Buffer {
    pub(super) fn read(&mut self, path: &Text, limit: usize) -> (Loan<'_>, Span) {
        // SAFETY: the SDK borrows the terminated path and constructs one
        // string, even on failure. The loan pins it until the reader finishes.
        let span = unsafe { xp_web_manifest(ptr::from_mut(self).cast(), path.ptr(), limit) };
        (Loan(self), span)
    }
}
impl Drop for Loan<'_> {
    fn drop(&mut self) {
        // SAFETY: read constructed one string here and all views have ended.
        unsafe { xp_web_manifest(ptr::from_mut(self.0).cast(), ptr::null(), 0) };
    }
}
