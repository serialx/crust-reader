//! Run the shipping viewer in a scripted world.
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
    /// The interface of epub/render/actions.rs over the scripted layer of Native.cpp. The p19
    /// test covers the shipping file.
    pub mod epub {
        use super::{scene::list, Raw};
        #[repr(C)]
        #[derive(Clone, Copy)]
        pub struct ActionLabels {
            pub messages: [*const u8; 2],
            pub progress: [u8; 2],
        }
        pub struct LabelledSource {
            pub owner: Raw,
            pub root: list::Replay,
            pub page: list::Replay,
            pub labels: ActionLabels,
            pub remember: unsafe fn(Raw, &ActionLabels) -> bool,
        }
        type Remember = unsafe fn(Raw, &ActionLabels) -> bool;
        thread_local!(static STORE: core::cell::Cell<Option<Remember>> = const { core::cell::Cell::new(None) });
        extern "C" {
            fn p23_labels(
                owner: Raw,
                root: list::Replay,
                page: list::Replay,
                labels: &ActionLabels,
                remember: unsafe extern "C" fn(Raw, &ActionLabels) -> bool,
                visit: list::Use,
                context: Raw,
                out: Raw,
                repeat: bool,
            ) -> bool;
        }
        unsafe extern "C" fn remember(owner: Raw, labels: &ActionLabels) -> bool {
            STORE.get().unwrap()(owner, labels)
        }
        pub unsafe fn replay_labels(
            source: &LabelledSource,
            visit: list::Use,
            context: Raw,
            out: Raw,
            repeat: bool,
        ) -> bool {
            STORE.set(Some(source.remember));
            p23_labels(
                source.owner,
                source.root,
                source.page,
                &source.labels,
                remember,
                visit,
                context,
                out,
                repeat,
            )
        }
    }
    pub mod dialog {
        pub mod replay {
            pub mod frame {
                pub unsafe fn viewer(heading: *const u8, body: *const u8, selection: u8) -> crate::Raw {
                    // SAFETY: the scripted viewer borrows both titles for this native trace.
                    unsafe { super::super::super::startup::replay::xp_native_dialog_begin(
                        core::ptr::null_mut(), heading, body, selection
                    ).cast_mut() }
                }
            }
        }
    }
    pub mod startup {
        pub mod replay {
            use crate::Raw;
            extern "C" {
                pub fn xp_native_dialog_begin(
                    layout: Raw,
                    heading: *const u8,
                    body: *const u8,
                    selection: u8,
                ) -> *const core::ffi::c_void;
            }
        }
    }
    pub mod popup {
        use super::Raw;
        #[repr(C)]
        #[derive(Clone, Copy, Default)]
        pub struct Rect {
            pub x: i16,
            pub y: i16,
            pub w: i16,
            pub h: i16,
        }
        pub use world::popup::{over_bands, Place};
        /// What over_bands of app/popup.rs calls. The native side measures and draws.
        mod world {
            use super::Raw;
            pub mod presentation_source {
                pub type Source = core::ffi::c_void;
            }
            pub mod epub {
                pub mod display {
                    pub trait Physical {}
                    pub enum Query {
                        UsesBandPath,
                    }
                }
            }
            pub struct Leaves;
            impl Leaves {
                fn query(&self, _: epub::display::Query) -> u32 {
                    1
                }
            }
            pub struct App {
                epub: Leaves,
            }
            pub fn app() -> Option<&'static App> {
                Some(&App { epub: Leaves })
            }
            pub mod scene {
                pub mod overlay {
                    use super::super::{App, Raw};
                    #[repr(C)]
                    pub struct Request {
                        pub message: *const u8,
                        pub bounds: *const [i32; 4],
                        pub progress: i32,
                        pub refresh: unsafe extern "C" fn(Raw),
                        pub options: *const core::ffi::c_void,
                    }
                    extern "C" {
                        fn p23_bounds(text: *const u8, out: *mut [i32; 4]);
                        pub fn xp_popup_submit(
                            request: *const Request,
                            provided: *const core::ffi::c_void,
                            canvas: bool,
                        ) -> bool;
                    }
                    pub unsafe fn bounds(_: &App, text: *const u8) -> [i32; 4] {
                        let mut out = [0; 4];
                        p23_bounds(text, &mut out);
                        out
                    }
                }
            }
            pub mod popup {
                use core::ptr;
                extern "C" {
                    #[link_name = "p23_fast"]
                    fn fast(_: super::Raw);
                }
                include!("over_bands.inc");
            }
        }
        extern "C" {
            fn p23_note(text: *const core::ffi::c_char);
        }
        pub fn restore_navigation() -> bool {
            unsafe { p23_note(c"navigation".as_ptr()) };
            true
        }
    }
    pub mod scene {
        use super::{xp_ui::ffi::*, Raw};
        pub mod list {
            include!("list.inc");
        }
    }
    #[path = "viewer.rs"]
    pub mod viewer;
}

/// The firmware binds these to the resource table, the renderer and the image leaves.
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

#[path = "SOURCE"]
mod display_source;
/// The firmware binds these to the epub leaves, the band geometry and the HAL.
mod panel {
    pub use super::display_source::{DisplayPlaneSource, DisplaySource};
    use super::{physical::GlyphTarget, Raw};
    extern "C" {
        fn p23_inverted() -> bool;
        fn p24_install(source: *mut DisplaySource) -> bool;
        fn p24_abandon();
        fn p24_x4() -> bool;
        fn p24_raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool;
        fn p24_panel(out: *mut [i32; 4]);
    }
    fn fact(index: usize) -> i32 {
        let mut out = [0; 4];
        unsafe { p24_panel(&mut out) };
        out[index]
    }
    pub fn width() -> i32 {
        fact(0)
    }
    pub fn height() -> i32 {
        fact(1)
    }
    pub fn first() -> u16 {
        fact(2) as u16
    }
    pub fn first_rows() -> u16 {
        fact(3) as u16
    }
    pub fn x4() -> bool {
        unsafe { p24_x4() }
    }
    pub fn inverted() -> bool {
        unsafe { p23_inverted() }
    }
    pub unsafe fn install(source: *mut DisplaySource) -> bool {
        p24_install(source)
    }
    pub unsafe fn detach() {
        p24_install(core::ptr::null_mut());
    }
    pub unsafe fn abandon() {
        p24_abandon()
    }
    pub unsafe fn raster(page: Raw, target: &GlyphTarget, pass: u8) -> bool {
        p24_raster(page, target, pass)
    }
}

use app::viewer::Session;
#[no_mangle]
unsafe extern "C" fn p23_open() -> Raw {
    Box::into_raw(Session::new()).cast()
}
#[no_mangle]
unsafe extern "C" fn p23_owner(session: Raw) -> Raw {
    (*session.cast::<Session>()).owner()
}
#[no_mangle]
unsafe extern "C" fn p23_step(session: Raw, operation: u8, argument: i32) {
    (*session.cast::<Session>()).step(operation, argument)
}
#[no_mangle]
unsafe extern "C" fn p23_close(session: Raw) {
    drop(Box::from_raw(session.cast::<Session>()));
}
