//! Compile the rows for the C3. The size assertions in rows.rs are the test.
#![no_std]
// Nothing calls the rows here.
#![allow(dead_code)]
use core::ffi::c_void;
type Raw = *mut c_void;

pub mod app {
    pub mod glyph {
        include!("glyph.inc");
    }
    pub mod list {
        include!("list.inc");
    }
    pub mod rows;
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
}
