#![forbid(unsafe_code)]
//! Download checks and cleanup. Native handle lifetimes belong to the SD HAL.
#![forbid(unsafe_code)]

use super::{file_name, Text};
use crate::hal::sd;
use core::ffi::CStr;

pub(super) fn remove_cover(cover: &Text) {
    let name = file_name(cover);
    if sd::exists(name) {
        sd::remove(name);
    }
}

pub(super) fn magic(path: &CStr) -> [u8; 4] {
    let mut bytes = [0; 4];
    sd::read_opds_prefix(path, &mut bytes);
    bytes
}
