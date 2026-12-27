// SAFETY(unsafe_code): The host driver holds the native canvas and fake file live and copies the URL during each parser call.
//! Run the same file, lock and URL observers on the J5I and shipping parsers.
#![allow(dead_code)]
#![cfg_attr(live, feature(allocator_api, alloc_error_hook))]
use std::{
    ffi::{c_char, c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_core::i18n::ids::{STR_INVALID_FONT_MANIFEST, STR_MEMORY_ERROR};

#[path = "../../../rust/crates/xp-ffi/src/json.rs"]
mod json;
#[path = "../../../rust/crates/xp-ffi/src/json_value.rs"]
mod json_value;
#[cfg(live)]
include!("live.rs");
#[cfg_attr(not(live), path = "reference.rs")]
mod manifest;

type Raw = *mut c_void;

extern "C" {
    fn lock_catalogue(canvas: Raw);
    fn unlock_catalogue(canvas: Raw);
    fn end_probe(file: Raw);
    fn parsed_url(data: *const u8, len: usize, count: usize, groups: usize);
    fn refuse_url() -> bool;
}
struct Guard(Raw);
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe { unlock_catalogue(self.0) }
    }
}
struct Screen {
    canvas: Raw,
}
impl Screen {
    fn lock(&self) -> Guard {
        unsafe { lock_catalogue(self.canvas) }
        Guard(self.canvas)
    }
    fn translate(&self, id: u16) -> &'static CStr {
        match id {
            STR_MEMORY_ERROR => c"memory",
            STR_INVALID_FONT_MANIFEST => c"invalid",
            _ => unreachable!(),
        }
    }
}
mod jobs {
    pub unsafe fn xp_update_end_probe(file: super::Raw) {
        super::end_probe(file);
    }
}

#[derive(Default)]
struct Text(Vec<u8>);
impl Text {
    fn read(n: usize, fill: impl FnOnce(&mut [u8])) -> Result<Self, ()> {
        if unsafe { refuse_url() } {
            return Err(());
        }
        let mut data = vec![0; n];
        fill(&mut data);
        Ok(Self(data))
    }
}

/// # Safety
/// The native canvas and fake file remain live for this call.
#[no_mangle]
pub unsafe extern "C" fn parse_catalogue(canvas: Raw) -> *const c_char {
    let mut catalogue = manifest::Catalog::default();
    let result = (Screen { canvas }).read_manifest(&mut catalogue);
    parsed_url(
        catalogue.base.0.as_ptr(),
        catalogue.base.0.len(),
        catalogue.count,
        catalogue.groups,
    );
    match result {
        Ok(()) => c"ok",
        Err(msg) => msg,
    }
    .as_ptr()
}
