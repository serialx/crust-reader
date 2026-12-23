// Stands for the recorded dialog of option_popup/white.rs. World.h keeps its steps and its pixels.
use super::Source;
use crate::Raw;
use core::{ffi::c_void, ptr};
use std_alloc::boxed::Box;

extern "C" {
    fn p22_orientation() -> u32;
    fn p22_dialog(
        turned: u8,
        live: Raw,
        saved: *const c_void,
        value: i16,
        charge: usize,
    ) -> *mut DialogFrame;
    fn p22_dialog_strip(frame: *const DialogFrame) -> *mut u8;
    fn p22_dialog_paint(frame: *const DialogFrame, first: i32, count: i32);
    fn p22_dialog_bytes(frame: *const DialogFrame) -> usize;
    fn p22_dialog_drop(frame: *mut DialogFrame);
}

/// Names a native frame. Its box owns no memory of its own.
#[repr(C)]
pub struct DialogFrame([u8; 0]);
impl Drop for DialogFrame {
    fn drop(&mut self) {
        unsafe { p22_dialog_drop(self) }
    }
}
impl DialogFrame {
    pub unsafe fn over(
        &mut self,
        first: i32,
        rows: i32,
        base: impl FnOnce(*mut u8) -> bool,
    ) -> *const u8 {
        let strip = p22_dialog_strip(self);
        if !base(strip) {
            return ptr::null();
        }
        p22_dialog_paint(self, first, rows);
        strip
    }
    pub unsafe fn bytes(&self) -> usize {
        p22_dialog_bytes(self)
    }
}
pub unsafe fn orientation() -> u8 {
    p22_orientation() as u8
}
pub unsafe fn oriented(target: u8, source: &Source, charge: usize) -> Option<Box<DialogFrame>> {
    // The page dialog draws its title. A message has no title.
    assert!(source.title);
    let frame = p22_dialog(target, source.live, source.saved, source.selection, charge);
    (!frame.is_null()).then(|| Box::from_raw(frame))
}
