#![allow(unsafe_code)]
//! Download/update screen models and bounded scenes; services retain I/O ownership.
pub mod ffi;
pub mod state;
pub mod view;
pub mod wire;
use crate::{
    model::ListState,
    scene::{Error, Rect},
    settings::{hits, settings_ffi, view as settings_view},
};
use core::ffi::{c_char, c_void};
pub type Label = unsafe extern "C" fn(*mut c_void, u32) -> *const c_char;
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Layout {
    pub list: settings_view::Layout,
    pub progress_height: i16,
    pub popup_padding: i16,
    pub popup_gap: i16,
    pub popup_side_margin: i16,
    pub selection_padding: i16,
    pub popup_radius: u8,
    pub popup_border: u8,
    pub reserved: [u8; 2],
}
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Services {
    pub rows: settings_ffi::Services,
    pub context: *mut c_void,
    pub text: Option<Label>,
    pub text_height: Option<unsafe extern "C" fn(*mut c_void, u32, i32, i16, u8, u8) -> i16>,
}
/// Constructed only by the ABI entry and its own fixtures.
struct Foreign<'a>(&'a Services, wire::Loan<'a>);
impl view::Labels for Foreign<'_> {
    fn present(&self, handle: u32) -> Result<bool, Error> {
        self.1.present(handle)
    }
    fn width(&self, handle: u32, font: i32, bold: u8) -> Result<i32, Error> {
        self.1.label_width(handle, font, bold)
    }
    fn height(
        &self,
        handle: u32,
        font: i32,
        width: i16,
        bold: u8,
        lines: u8,
    ) -> Result<i16, Error> {
        let callback = self.0.text_height.ok_or(Error::Invalid)?;
        // SAFETY: The foreign entry keeps the context live during layout.
        let height = unsafe { callback(self.0.context, handle, font, width, bold, lines) };
        if (0..=4096).contains(&height) {
            Ok(height)
        } else {
            Err(Error::Invalid)
        }
    }
}
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Feedback {
    pub list: ListState,
    pub rows: hits::Layout,
    pub popup: Rect,
    pub options: [Rect; 2],
    pub last_percent: u32,
    pub rendered: u8,
    pub reserved: [u8; 3],
}
#[cfg(test)]
mod tests;

#[cfg(test)]
mod abi;

#[cfg(test)]
mod build_tests;
