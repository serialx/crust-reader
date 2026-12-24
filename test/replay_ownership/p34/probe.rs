//! The shipping scene/shown.rs with scripted services. Shown.cpp owns the world.
#![feature(optimize_attribute)]
#![allow(dead_code, private_interfaces)]
extern crate self as xp_core;
extern crate self as xp_ui;

pub mod glyph {
    include!("WORK/glyph.rs");
}
pub mod scene {
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct Rect {
        pub x: i16,
        pub y: i16,
        pub w: i16,
        pub h: i16,
    }
    #[derive(Clone, Copy)]
    pub enum Refresh {
        Fast = 1,
        Half = 2,
    }
}
#[path = "ROOT/rust/crates/xp-ffi/src/display/source.rs"]
pub mod display_source;
pub mod page_render {
    pub mod direct {
        #[repr(C)]
        pub struct Target {
            pub glyphs: crate::glyph::GlyphTarget,
            fonts: *mut u8,
            native: *mut u8,
            inverted: u8,
        }
        extern "C" {
            pub fn xp_native_render_target(out: *mut Target) -> u8;
        }
    }
}
mod app {
    #[path = "WORK/source.rs"]
    pub mod presentation_source;
    pub mod abi {
        pub const MEMORY_DEFAULT: u8 = 0;
        pub struct Resources {
            pub refresh: unsafe extern "C" fn(u8),
        }
    }
    pub mod resources {
        extern "C" {
            fn p34_allocate(bytes: usize) -> *mut u8;
            fn p34_free(data: *mut u8);
        }
        pub struct Buffer(*mut u8, usize);
        impl Buffer {
            pub fn allocate(_: &super::abi::Resources, _: u8, len: usize) -> Option<Self> {
                let data = unsafe { p34_allocate(len) };
                (!data.is_null()).then_some(Self(data, len))
            }
            pub fn as_ptr(&self) -> *mut u8 {
                self.0
            }
            pub fn len(&self) -> usize {
                self.1
            }
        }
        impl Drop for Buffer {
            fn drop(&mut self) {
                unsafe { p34_free(self.0) }
            }
        }
    }
    pub mod epub {
        pub mod band_geometry {
            extern "C" {
                fn p34_geometry(out: *mut usize);
            }
            pub struct BandGeometry {
                pub width: usize,
                pub height: usize,
                pub stride: usize,
                first: usize,
                rows: usize,
            }
            impl BandGeometry {
                pub fn current() -> Self {
                    let mut g = [0; 5];
                    unsafe { p34_geometry(g.as_mut_ptr()) };
                    let [width, height, stride, first, rows] = g;
                    Self {
                        width,
                        height,
                        stride,
                        first,
                        rows,
                    }
                }
                pub fn first(&self) -> usize {
                    self.first
                }
                pub fn first_rows(&self) -> usize {
                    self.rows
                }
            }
        }
        pub mod book_owner {
            pub mod log {
                extern "C" {
                    fn p34_log(text: *const u8, len: usize);
                }
                pub fn with_tail(
                    _: &crate::app::epub::Leaves,
                    level: u8,
                    origin: &[u8],
                    text: core::fmt::Arguments<'_>,
                    _: &[&[u8]],
                ) {
                    assert!(level == 2 && origin == b"FBF");
                    let text = format!("{text}");
                    unsafe { p34_log(text.as_ptr(), text.len()) }
                }
            }
        }
        pub mod display {
            use crate::display_source::DisplaySource;
            extern "C" {
                fn p34_inverted() -> bool;
                fn p34_cleanup(value: u32);
                fn p34_source(source: *mut DisplaySource) -> bool;
            }
            pub enum Query {
                Inverted,
            }
            pub enum Kind {
                Cleanup,
            }
            pub struct Op {
                pub value: u32,
            }
            impl Op {
                pub fn new(_: Kind) -> Self {
                    Self { value: 0 }
                }
            }
            pub trait Physical {
                fn query(&self, query: Query) -> u32;
                fn operation(&self, op: &Op) -> u32;
                fn source(&self, source: *mut DisplaySource) -> bool;
            }
            impl Physical for super::Leaves {
                fn query(&self, _: Query) -> u32 {
                    unsafe { p34_inverted() as u32 }
                }
                fn operation(&self, op: &Op) -> u32 {
                    unsafe { p34_cleanup(op.value) };
                    0
                }
                fn source(&self, source: *mut DisplaySource) -> bool {
                    unsafe { p34_source(source) }
                }
            }
        }
        pub struct Leaves;
    }
    pub struct App {
        pub resources: &'static abi::Resources,
        pub epub: &'static epub::Leaves,
    }
    extern "C" {
        fn p34_refresh(kind: u8);
        fn p34_delay();
    }
    static RESOURCES: abi::Resources = abi::Resources {
        refresh: p34_refresh,
    };
    static APP: App = App {
        resources: &RESOURCES,
        epub: &epub::Leaves,
    };
    pub fn app() -> Option<&'static App> {
        Some(&APP)
    }
    pub mod scene {
        pub mod list {
            pub(in crate::app) use crate::app::presentation_source::Rows;
            extern "C" {
                pub(in crate::app) fn xp_native_source_publish(source: *const core::ffi::c_void);
            }
        }
        /// No list lends its frame here. The shipping text is in popup/Sources.cpp.
        pub mod overlay {
            use crate::app::presentation_source::{Source, Use};
            pub unsafe fn visit(source: *const Source, visit: Use, context: *mut core::ffi::c_void) {
                ((*source).replay)((*source).owner, visit, context, core::ptr::null_mut(), false);
            }
        }
        #[path = "WORK/shown.rs"]
        pub mod shown;
    }
    #[no_mangle]
    unsafe extern "C" fn p34_flash(
        rows: *mut presentation_source::Rows,
        shown: *const presentation_source::Source,
        border: crate::scene::Rect,
    ) -> bool {
        scene::shown::flash(&APP, rows, shown, border, || p34_delay())
    }
}
