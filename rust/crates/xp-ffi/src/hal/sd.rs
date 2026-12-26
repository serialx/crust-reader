// SAFETY(unsafe_code): The storage HAL constructs and destroys C++ file and library handles in caller-owned slots.
//! Shared path operations from lib/hal/WebStorage.cpp. The HAL owns the storage lock.
#[cfg(not(feature = "app-test"))]
use crate::{
    font_sd::{
        xp_native_sd_file_close, xp_native_sd_file_read, xp_native_sd_handle_destroy,
        xp_native_sd_handle_init,
    },
    library::builder::{self, LibraryIo},
};
use core::ffi::{c_char, c_void, CStr};
#[cfg(not(feature = "app-test"))]
use core::{mem::MaybeUninit, ptr};
use xp_core::sdfont::io::Slot;

unsafe extern "C" {
    fn xp_opds_ensure(path: *const c_char) -> bool;
    fn xp_opds_clear_directory(path: *const c_char) -> bool;
    fn xp_opds_open(file: *mut Slot, path: *const c_char) -> bool;
    #[cfg(not(feature = "app-test"))]
    fn xp_opds_library(storage: *mut c_void, dirty: *mut *mut u8) -> *const LibraryIo;
    pub(crate) fn xp_web_sd_exists(path: *const c_char) -> bool;
    pub(crate) fn xp_web_sd_mkdir(path: *const c_char) -> bool;
    pub(crate) fn xp_web_sd_remove(path: *const c_char) -> bool;
    pub(crate) fn xp_web_sd_replace(temp: *const c_char, path: *const c_char) -> bool;
    pub(crate) fn xp_web_sd_opened(slot: *mut Slot) -> bool;
}

pub(crate) fn exists(path: &CStr) -> bool {
    // SAFETY: the HAL reads the terminated path only during this call.
    unsafe { xp_web_sd_exists(path.as_ptr()) }
}

pub(crate) fn mkdir(path: &CStr) -> bool {
    // SAFETY: the HAL reads the terminated path only during this call.
    unsafe { xp_web_sd_mkdir(path.as_ptr()) }
}

pub(crate) fn remove(path: &CStr) {
    // SAFETY: the HAL reads the terminated path only during this call.
    unsafe { xp_web_sd_remove(path.as_ptr()) };
}

pub(crate) fn replace(temp: &CStr, path: &CStr) -> bool {
    // SAFETY: both names stay terminated and borrowed through replacement.
    unsafe { xp_web_sd_replace(temp.as_ptr(), path.as_ptr()) }
}

pub(crate) fn ensure(path: &CStr) -> bool {
    // SAFETY: the HAL borrows the terminated name only during the call.
    unsafe { xp_opds_ensure(path.as_ptr()) }
}

pub(crate) fn clear_directory(path: &CStr) -> bool {
    // SAFETY: the HAL borrows the terminated name only during the call.
    unsafe { xp_opds_clear_directory(path.as_ptr()) }
}

#[cfg(not(feature = "app-test"))]
/// Read once, preserving the caller's tail on an error or a short read.
pub(crate) fn read_opds_prefix(path: &CStr, bytes: &mut [u8; 4]) {
    struct File<'a>(&'a mut MaybeUninit<Slot>);
    impl Drop for File<'_> {
        fn drop(&mut self) {
            let slot = self.0.as_mut_ptr();
            // SAFETY: read_opds_prefix initialized this handle in place. Close even a failed
            // open that left a live handle, then destroy at its original address.
            unsafe {
                if xp_web_sd_opened(slot) {
                    xp_native_sd_file_close(slot);
                }
                xp_native_sd_handle_destroy(slot);
            }
        }
    }

    let mut slot = MaybeUninit::uninit();
    // SAFETY: construct one HalFile in aligned storage and borrow it exclusively
    // until the guard closes and destroys it. Neither argument escapes the call.
    unsafe {
        xp_native_sd_handle_init(slot.as_mut_ptr());
        let file = File(&mut slot);
        if xp_opds_open(file.0.as_mut_ptr(), path.as_ptr()) {
            xp_native_sd_file_read(file.0.as_mut_ptr(), bytes.as_mut_ptr(), bytes.len());
        }
    }
}

/// The loop task borrows the global dirty byte only for this operation.
/// No caller-provided callback can reenter while the marker is live.
#[cfg(not(feature = "app-test"))]
pub(crate) fn mark_library_dirty() {
    const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
    struct Marker<'a>(&'a mut MaybeUninit<[usize; WORDS]>);
    impl Drop for Marker<'_> {
        fn drop(&mut self) {
            // SAFETY: a null dirty output destroys the live marker in its original slot.
            unsafe { xp_opds_library(self.0.as_mut_ptr().cast(), ptr::null_mut()) };
        }
    }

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
