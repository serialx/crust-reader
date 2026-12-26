//! Shared path operations from lib/hal/WebStorage.cpp. The HAL owns the storage lock.
use core::ffi::{c_char, CStr};
use xp_core::sdfont::io::Slot;

unsafe extern "C" {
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
