//! The shaping service of the firmware, with C entry points for FontShapingTest.cpp.
#![allow(dead_code)]

#[path = "../../../rust/crates/xp-ffi/src/font_shape/device.rs"]
mod device;

use device::with_engine;
use std::{ffi::c_char, ffi::CStr, slice};
use xp_shape::{
    scripts::contains_indic,
    service::Shaping,
    shaper::reorder::reorder_for_display,
    text::{visual, Bytes},
};

/// Passes the visual text of `text` to `take`.
///
/// # Safety
/// The strings end with a NUL, and `take` accepts any bytes.
#[no_mangle]
pub unsafe extern "C" fn shaping_visual(
    path: *const c_char,
    text: *const c_char,
    take: extern "C" fn(*const u8, usize),
) {
    let (path, text) = (CStr::from_ptr(path), CStr::from_ptr(text));
    let mut out = Bytes::new();
    let shown = visual(text.to_bytes(), &mut out, contains_indic, |text, out| {
        with_engine(|shaping| shaping.shape_card(path, 0, text, out)) == Some(true)
            || reorder_for_display(text, out)
    });
    take(shown.as_ptr(), shown.len());
}

#[no_mangle]
pub extern "C" fn shaping_scope(begin: bool) {
    with_engine(|shaping| {
        if begin {
            shaping.begin_scope()
        } else {
            shaping.end_scope()
        }
    });
}

#[no_mangle]
pub extern "C" fn shaping_release() {
    with_engine(Shaping::release);
}

/// Bytes in use, runs shaped and runs reused.
///
/// # Safety
/// `out` has room for three values.
#[no_mangle]
pub unsafe extern "C" fn shaping_stats(out: *mut usize) {
    let stats = with_engine(|shaping| shaping.stats()).expect("the engine is not in use");
    slice::from_raw_parts_mut(out, 3).copy_from_slice(&[
        stats.current,
        stats.shaped_runs as usize,
        stats.reused_runs as usize,
    ]);
}
