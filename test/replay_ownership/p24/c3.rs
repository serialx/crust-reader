//! Compile the passes and rows for the C3. The size assertions are the test.
#![no_std]
// Nothing calls them here.
#![allow(dead_code)]
use core::ffi::c_void;
type Raw = *mut c_void;

#[path = "SOURCE"]
mod display_source;
pub mod app {
    pub mod glyph {
        include!("glyph.inc");
    }
    pub mod list {
        include!("list.inc");
    }
    pub mod passes;
    pub mod rows;
    // The host adapter packs a scripted page. On C3 the owner is one
    // non-null pointer, asserted again for Box<Page> in the linked image.
    pub mod pages {
        pub struct Owned(core::ptr::NonNull<u8>);
        impl Owned {
            pub fn paint(&self, _: &super::glyph::GlyphTarget) -> bool {
                false
            }
        }
    }
    pub mod physical {
        pub use super::glyph::GlyphTarget;
        use crate::Raw;
        extern "C" {
            pub fn allocate(bytes: usize) -> *mut u8;
            pub fn free(data: *mut u8);
            pub fn stride() -> usize;
            pub fn target() -> GlyphTarget;
            pub fn raster(page: Raw, target: &GlyphTarget) -> bool;
            pub fn release(page: Raw);
        }
    }
    pub mod panel {
        use super::physical::GlyphTarget;
        pub use crate::display_source::{DisplayPlaneSource, DisplaySource};
        use crate::Raw;
        extern "C" {
            pub fn install(source: *mut DisplaySource) -> bool;
            pub fn detach();
            pub fn abandon();
            #[link_name = "plane"]
            pub fn raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool;
        }
        pub fn width() -> i32 {
            792
        }
        pub fn height() -> i32 {
            528
        }
        pub fn first() -> u16 {
            480
        }
        pub fn first_rows() -> u16 {
            48
        }
        pub fn x4() -> bool {
            false
        }
        pub fn inverted() -> bool {
            false
        }
    }
}
