//! The browser's local file operations. The HAL owns synchronization and file handles.
use super::Text;
use crate::{
    font_sd::{
        xp_native_sd_file_close, xp_native_sd_file_read, xp_native_sd_handle_destroy,
        xp_native_sd_handle_init,
    },
    hal::sd,
    library::builder::{self, LibraryIo},
};
use core::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::sdfont::io::Slot;

unsafe extern "C" {
    fn xp_opds_ensure(path: *const c_char) -> bool;
    fn xp_opds_clear_directory(path: *const c_char) -> bool;
    fn xp_opds_open(file: *mut Slot, path: *const c_char) -> bool;
    fn xp_opds_library(storage: *mut c_void, dirty: *mut *mut u8) -> *const LibraryIo;
}

pub(super) fn path(text: &Text) -> &CStr {
    // SAFETY: Text::wire lends a terminated string (also for empty text).
    unsafe { CStr::from_ptr(text.wire().data.cast()) }
}

pub(super) fn ensure(path: &CStr) -> bool {
    // SAFETY: the HAL borrows the terminated name only during the call.
    unsafe { xp_opds_ensure(path.as_ptr()) }
}

pub(super) fn clear_directory(path: &CStr) -> bool {
    // SAFETY: the HAL borrows the terminated name only during the call.
    unsafe { xp_opds_clear_directory(path.as_ptr()) }
}

pub(super) fn remove_cover(cover: &Text) {
    let name = path(cover);
    if sd::exists(name) {
        sd::remove(name);
    }
}

struct File<'a>(&'a mut MaybeUninit<Slot>);
impl Drop for File<'_> {
    fn drop(&mut self) {
        let slot = self.0.as_mut_ptr();
        // SAFETY: magic initialized this handle in place. Close even a failed
        // open that left a live handle, then destroy at its original address.
        unsafe {
            if sd::xp_web_sd_opened(slot) {
                xp_native_sd_file_close(slot);
            }
            xp_native_sd_handle_destroy(slot);
        }
    }
}

pub(super) fn magic(path: &CStr) -> [u8; 4] {
    let mut bytes = [0; 4];
    let mut slot = MaybeUninit::uninit();
    // SAFETY: the HAL constructs one HalFile in aligned storage. The guard
    // borrows it exclusively until destruction. A short read leaves a zero tail.
    unsafe {
        xp_native_sd_handle_init(slot.as_mut_ptr());
        let file = File(&mut slot);
        if xp_opds_open(file.0.as_mut_ptr(), path.as_ptr()) {
            xp_native_sd_file_read(file.0.as_mut_ptr(), bytes.as_mut_ptr(), bytes.len());
        }
    }
    bytes
}

const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
struct Marker<'a>(&'a mut MaybeUninit<[usize; WORDS]>);
impl Drop for Marker<'_> {
    fn drop(&mut self) {
        // SAFETY: a null dirty output destroys the live marker in its original slot.
        unsafe { xp_opds_library(self.0.as_mut_ptr().cast(), ptr::null_mut()) };
    }
}

pub(super) fn mark_library_dirty() {
    let mut storage = MaybeUninit::uninit();
    let mut dirty = ptr::null_mut();
    // SAFETY: dirtyServices constructs a bounded Marker and lends its I/O
    // and the loop-task dirty flag until the guard destroys the marker.
    unsafe {
        let marker = Marker(&mut storage);
        let io = xp_opds_library(marker.0.as_mut_ptr().cast(), &mut dirty);
        builder::dirty(&*io, &mut *dirty, 1);
    }
}
