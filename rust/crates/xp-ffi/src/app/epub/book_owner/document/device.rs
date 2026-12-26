#![allow(unsafe_code)]
// SAFETY(unsafe_code): the pinned SDK file and ROM digest are initialized, borrowed and dropped by C++.
//! The SDK file and digest share pinned, caller-owned storage.
use super::Text;
use core::{ffi::c_void, marker::PhantomPinned, mem::MaybeUninit, pin::Pin};

unsafe extern "C" {
    fn xp_doc_init(slot: *mut c_void);
    fn xp_doc_drop(slot: *mut c_void);
    fn xp_doc_open(slot: *mut c_void, path: *const u8) -> bool;
    fn xp_doc_size(slot: *mut c_void) -> u32;
    fn xp_doc_seek(slot: *mut c_void, offset: u32) -> bool;
    fn xp_doc_read(slot: *mut c_void, bytes: *mut u8, count: u32) -> i32;
    fn xp_doc_begin(slot: *mut c_void);
    fn xp_doc_add(slot: *mut c_void, bytes: *const u8, count: u32);
    fn xp_doc_finish(slot: *mut c_void, output: *mut u8);
}

pub(super) struct Storage {
    words: MaybeUninit<[usize; 32]>,
    _pin: PhantomPinned,
}
impl Default for Storage {
    fn default() -> Self {
        Self {
            words: MaybeUninit::uninit(),
            _pin: PhantomPinned,
        }
    }
}
pub(super) struct Document<'a>(Pin<&'a mut Storage>);
impl<'a> Document<'a> {
    pub(super) fn new(storage: Pin<&'a mut Storage>) -> Self {
        let mut doc = Self(storage);
        // SAFETY: C++ asserts size and alignment and constructs in place until Drop.
        unsafe { xp_doc_init(doc.slot()) };
        doc
    }
    fn slot(&mut self) -> *mut c_void {
        // SAFETY: only lend the pinned allocation. No field is moved.
        unsafe {
            self.0
                .as_mut()
                .get_unchecked_mut()
                .words
                .as_mut_ptr()
                .cast()
        }
    }
    pub(super) fn open(&mut self, path: &Text) -> bool {
        // SAFETY: Text supplies a terminated path borrowed only during open.
        unsafe { xp_doc_open(self.slot(), path.wire().data) }
    }
    pub(super) fn size(&mut self) -> u32 {
        // SAFETY: the slot contains a live HalFile.
        unsafe { xp_doc_size(self.slot()) }
    }
    pub(super) fn seek(&mut self, offset: u32) -> bool {
        // SAFETY: the slot contains a live HalFile.
        unsafe { xp_doc_seek(self.slot(), offset) }
    }
    pub(super) fn read<'b>(&mut self, bytes: &'b mut [u8]) -> Option<&'b [u8]> {
        // SAFETY: the exclusive output slice covers the requested count.
        let n = unsafe { xp_doc_read(self.slot(), bytes.as_mut_ptr(), bytes.len() as u32) };
        bytes.get(..n as usize)
    }
    pub(super) fn begin(&mut self) {
        // SAFETY: initialize the digest in the live native slot.
        unsafe { xp_doc_begin(self.slot()) };
    }
    pub(super) fn add(&mut self, bytes: &[u8]) {
        // SAFETY: hash starts the digest before adding any borrowed sample.
        unsafe { xp_doc_add(self.slot(), bytes.as_ptr(), bytes.len() as u32) };
    }
    pub(super) fn finish(&mut self, digest: &mut [u8; 16]) {
        // SAFETY: the live MD5 context writes exactly 16 bytes.
        unsafe { xp_doc_finish(self.slot(), digest.as_mut_ptr()) };
    }
}
impl Drop for Document<'_> {
    fn drop(&mut self) {
        // SAFETY: only new constructs this guard, and the slot is still pinned.
        unsafe { xp_doc_drop(self.slot()) };
    }
}
