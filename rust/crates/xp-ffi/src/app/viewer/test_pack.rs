//! Pages for the comparison with the former native viewer in test/viewer_page.
use super::{sleep_art, viewer_page as page, Box};
use crate::bitmap::{Hal, Reader};
use core::{ffi::c_void, ptr};
#[path = "pack.rs"]
mod pack;

/// Null: refused, and `shortage` says if memory was short.
#[no_mangle]
unsafe extern "C" fn xp_test_viewer_pack(
    reader: &mut Reader,
    file: *mut c_void,
    target: &xp_core::glyph::GlyphTarget,
    absolute: bool,
    dither: bool,
    inverted: bool,
    shortage: &mut bool,
) -> *mut c_void {
    let mut open = pack::Open {
        reader,
        file: Hal::new(file),
        shortage: false,
    };
    match pack::pack(
        &mut open,
        target,
        absolute,
        dither,
        inverted,
        &mut pack::Heap,
    ) {
        Ok(page) => Box::into_raw(page).cast(),
        Err(memory) => {
            *shortage = memory;
            ptr::null_mut()
        }
    }
}
