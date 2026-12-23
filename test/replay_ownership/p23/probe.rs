//! Run the shipping viewer bands and the same file over the Rust rows in one scripted world.
#![allow(dead_code, unused_imports, unused_unsafe, clippy::all)]
use core::ffi::c_void;
type Raw = *mut c_void;

mod image {
    use super::app::xp_core::image::frame::Target;
    pub unsafe extern "C" fn xp_viewer_packed_rows(
        _: &Target,
        _: i32,
        _: i32,
        _: i32,
        _: i32,
        _: *const u8,
        _: u8,
    ) {
    }
}
mod app {
    use super::Raw;
    pub mod abi {
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
        impl Text {
            pub const fn from_bytes(bytes: &[u8]) -> Self {
                Self {
                    data: bytes.as_ptr(),
                    len: bytes.len(),
                }
            }
            pub fn bytes<'a>(self) -> Option<&'a [u8]> {
                Some(unsafe { core::slice::from_raw_parts(self.data, self.len) })
            }
        }
    }
    pub mod xp_core {
        pub mod image {
            pub mod frame {
                pub struct Target;
            }
        }
        pub mod glyph {
            include!("glyph.inc");
        }
    }
    pub mod xp_ui {
        pub mod utility {
            #[repr(C)]
            pub struct Layout(u8);
        }
        pub mod ffi {
            // Larger than the native descriptors. Zero is a valid empty scene.
            #[repr(C)]
            #[derive(Default)]
            pub struct SceneView([usize; 8]);
            #[repr(C)]
            #[derive(Default)]
            pub struct Paint([usize; 8]);
        }
    }
    pub mod popup {
        use super::Raw;
        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        pub struct Rect([i16; 4]);
        extern "C" {
            pub fn xp_native_popup_band(
                message: *const u8,
                bounds: *mut Rect,
                percent: i32,
                white: bool,
                viewer: *const core::ffi::c_void,
            ) -> bool;
            fn p23_note(text: *const core::ffi::c_char);
        }
        pub fn restore_navigation() -> bool {
            unsafe { p23_note(c"navigation".as_ptr()) };
            true
        }
    }
    pub mod scene {
        use super::{xp_ui::ffi::*, Raw};
        #[repr(C)]
        pub enum SimpleScreen {
            Viewer,
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                length: usize,
                scene: *const SceneView,
                paint: *const Paint,
                operands: Raw,
            ) -> Raw;
        }
        pub mod list {
            include!("list.inc");
        }
    }
    #[path = "shipping.rs"]
    pub mod shipping;
    #[path = "switched.rs"]
    pub mod switched;
}

/// The services that the switch binds to the resource table, the renderer and the image leaves.
mod physical {
    pub use super::app::xp_core::glyph::GlyphTarget;
    use super::{app::xp_core::glyph::Clip, Raw};
    extern "C" {
        fn p23_allocate(bytes: usize) -> *mut u8;
        fn p23_free(data: *mut u8);
        fn p23_stride() -> i32;
        fn p23_target(out: *mut GlyphTarget);
        fn p23_raster(page: Raw, target: &GlyphTarget) -> bool;
        fn p23_release(page: Raw);
    }
    pub unsafe fn allocate(bytes: usize) -> *mut u8 {
        p23_allocate(bytes)
    }
    pub unsafe fn free(data: *mut u8) {
        p23_free(data)
    }
    pub unsafe fn stride() -> usize {
        p23_stride() as usize
    }
    pub unsafe fn target() -> GlyphTarget {
        let mut out = core::mem::MaybeUninit::uninit();
        p23_target(out.as_mut_ptr());
        out.assume_init()
    }
    pub unsafe fn raster(page: Raw, target: &GlyphTarget) -> bool {
        p23_raster(page, target)
    }
    pub unsafe fn release(page: Raw) {
        p23_release(page)
    }
}

enum Session {
    Shipping(Box<app::shipping::Session>),
    Switched(Box<app::switched::Session>),
}
#[no_mangle]
unsafe extern "C" fn p23_open(switched: bool) -> *mut c_void {
    Box::into_raw(Box::new(if switched {
        Session::Switched(app::switched::Session::new())
    } else {
        Session::Shipping(app::shipping::Session::new())
    }))
    .cast()
}
#[no_mangle]
unsafe extern "C" fn p23_owner(session: Raw) -> Raw {
    match &*session.cast::<Session>() {
        Session::Shipping(s) => s.owner(),
        Session::Switched(s) => s.owner(),
    }
}
#[no_mangle]
unsafe extern "C" fn p23_step(session: Raw, operation: u8, argument: i32) {
    match &mut *session.cast::<Session>() {
        Session::Shipping(s) => s.step(operation, argument),
        Session::Switched(s) => s.step(operation, argument),
    }
}
#[no_mangle]
unsafe extern "C" fn p23_close(session: Raw) {
    drop(Box::from_raw(session.cast::<Session>()));
}
