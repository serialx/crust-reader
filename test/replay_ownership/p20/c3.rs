//! Compile the rows for the C3. The size assertions in rows.rs and below are the test.
#![no_std]
// Nothing calls the rows here.
#![allow(dead_code, private_interfaces)]
use core::ffi::c_void;
type Raw = *mut c_void;

#[path = "ROOT/rust/crates/xp-ui/src/scene.rs"]
pub mod scene;
pub mod xp_ui {
    pub use crate::scene;
    pub mod boot {
        #[path = "ROOT/rust/crates/xp-ui/src/boot/view.rs"]
        pub mod view;
    }
}
pub mod app {
    use super::Raw;
    use physical::GlyphTarget;
    #[path = "ROOT/rust/crates/xp-ffi/src/app/stable_owner.rs"]
    pub mod stable_owner;
    pub mod glyph {
        include!("glyph.inc");
    }
    #[path = "ROOT/rust/crates/xp-ffi/src/display/source.rs"]
    pub mod source;
    pub mod list {
        include!("list.inc");
    }
    mod rows;
    const _: () = assert!(
        core::mem::size_of::<rows::Labels>() == 12
            && core::mem::size_of::<source::DisplayPlaneSource>() == 28
    );
    struct Displayed {
        labels: rows::Labels,
    }
    struct Raster;
    impl Raster {
        unsafe extern "C" fn paint(&self, _: &GlyphTarget) -> bool {
            false
        }
    }
    struct Detached;
    impl Detached {
        unsafe extern "C" fn band(&mut self, _: i32, _: i32) -> *const u8 {
            core::ptr::null()
        }
        unsafe extern "C" fn prepare(&mut self) -> bool {
            false
        }
        unsafe extern "C" fn release_pixels(&mut self) {}
        unsafe extern "C" fn release(_: *mut Self) {}
    }
    unsafe extern "C" fn paint(_: Raw, _: &GlyphTarget, _: u8) -> bool {
        false
    }
    unsafe extern "C" fn replay(_: Raw, _: list::Use, _: Raw, _: Raw, _: bool) -> bool {
        false
    }
    pub mod physical {
        pub use super::{
            glyph::GlyphTarget,
            source::{DisplayPlaneSource, DisplaySource},
        };
        use super::{
            list::{Replay, Use},
            Raw,
        };
        use crate::{scene::Scene, xp_ui::boot::view::Layout};
        pub struct BandGeometry {
            pub width: usize,
            pub height: usize,
            pub stride: usize,
        }
        impl BandGeometry {
            pub fn first(&self) -> usize {
                0
            }
            pub fn first_rows(&self) -> usize {
                80
            }
        }
        pub fn geometry() -> BandGeometry {
            BandGeometry {
                width: 800,
                height: 480,
                stride: 100,
            }
        }
        pub struct Strip(*mut u8);
        impl Strip {
            pub unsafe fn new(_: usize) -> Option<Self> {
                None
            }
            pub fn as_ptr(&self) -> *mut u8 {
                self.0
            }
        }
        type Remember<L> = unsafe extern "C" fn(Raw, &L) -> bool;
        #[allow(clippy::too_many_arguments)]
        pub unsafe fn actions<L>(
            _: (Raw, Replay),
            _: Replay,
            _: &L,
            _: Remember<L>,
            _: Use,
            _: Raw,
            _: Raw,
            _: bool,
        ) -> bool {
            false
        }
        extern "C" {
            pub fn target() -> GlyphTarget;
            pub fn inverted() -> bool;
            pub fn install(source: *mut DisplaySource) -> bool;
            pub fn detach();
            pub fn abandon();
            pub fn refused();
            pub fn publish(owner: Raw, replay: Replay);
            pub fn allows_changed_source(out: Raw) -> bool;
            pub fn label() -> *const u8;
            pub fn error_layout(layout: &mut Layout);
            pub fn text_width(text: *const u8, font: i32, style: u8) -> i32;
        }
        pub unsafe fn list_deliver(_: &Scene, _: *const u8, _: Use, _: Raw, _: Raw) -> bool {
            false
        }
        pub unsafe fn list_present(_: &Scene, _: *const u8) -> bool {
            false
        }
    }
}
