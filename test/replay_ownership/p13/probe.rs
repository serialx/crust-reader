#![allow(dead_code)]
mod app {
    use core::{ffi::c_void, mem::size_of, ptr};
    type Raw = *mut c_void;
    const COMMANDS: u16 = 23;
    mod replay;
    pub mod ffi {
        use super::*;
        #[repr(C)]
        pub struct SceneView {
            commands: Raw,
            text: Raw,
            interactions: Raw,
            pub generation: u32,
            pub command_count: u16,
            tail: [u16; 3],
        }
    }
    #[repr(C)]
    struct Frame {
        labels: *const *const u8,
        fonts: Raw,
        font: i32,
    }
    #[no_mangle]
    unsafe extern "C" fn record(surface: Raw, scene: &ffi::SceneView, frame: &Frame) -> Raw {
        replay::prepare(surface, frame, scene, ptr::null_mut())
    }
    pub mod scene {
        use super::*;
        pub mod list {
            use super::*;
            include!("list.rs");
        }
        #[repr(u8)]
        pub enum SimpleScreen {
            Details = 17,
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                length: usize,
                view: *const ffi::SceneView,
                paint: *const u8,
                operands: Raw,
            ) -> Raw;
        }
    }
    pub mod startup {
        pub mod replay {
            use super::super::{scene::list::*, Raw};
            include!("binding.rs");
        }
    }
}
