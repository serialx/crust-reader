#![allow(dead_code)]
extern crate self as xp_ui;
use core::ffi::c_void;
pub mod scene;
#[repr(C)]
struct PaintedList {
    commands: *mut scene::Command,
    labels: [*const c_void; 7],
    capacity: u16,
    count: u16,
    flags: [u8; 3],
    captions: *const c_void,
    preview: *mut c_void,
}
#[repr(C)]
struct SceneView {
    commands: *const scene::Command,
    text: *const u8,
    hits: *const c_void,
    generation: u32,
    command_count: u16,
    rest: [u16; 3],
}
mod app {
    use super::{c_void, PaintedList, SceneView};
    mod scene {
        use super::*;
        #[repr(u8)]
        pub enum SimpleScreen {
            PaintedList = 14,
        }
        pub mod list {
            type Raw = *mut super::c_void;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                len: usize,
                scene: *const SceneView,
                resources: *const [usize; 5],
                binding: *mut c_void,
            ) -> *mut c_void;
        }
    }
    mod startup {
        pub mod replay {
            use super::super::scene::list::{Replay, Use};
            type Raw = *mut super::super::c_void;
            include!("binding.rs");
        }
    }
    mod recorded;
    #[no_mangle]
    unsafe extern "C" fn prepare(list: &mut PaintedList, view: &SceneView) -> bool {
        !recorded::prepare(list, view).is_null()
    }
    #[no_mangle]
    unsafe extern "C" fn parent(p: *const c_void) -> *const c_void {
        recorded::parent(p)
    }
}
