#![allow(dead_code)]
mod xp_ui {
    pub mod scene;
    pub mod xtc {
        pub const TITLE: u32 = 0x8000_0001;
        pub const FOOTER: u32 = 0x8000_0010;
    }
    pub mod ffi {
        use core::ffi::c_void;
        #[repr(C)]
        pub struct SceneView {
            pub commands: *const super::scene::Command,
            pub text: *const u8,
            pub interactions: *const super::scene::Interaction,
            pub generation: u32,
            pub command_count: u16,
            pub text_len: u16,
            pub interaction_count: u16,
            pub refresh: u8,
            pub reserved: u8,
        }
        #[repr(C)]
        pub struct Paint {
            pub context: *mut c_void,
            pub clear: Option<extern "C" fn()>,
            pub text: Option<extern "C" fn()>,
            pub resource_valid: Option<extern "C" fn()>,
            pub resource: Option<extern "C" fn()>,
        }
    }
}
mod app {
    use crate::xp_ui::{
        ffi::SceneView,
        scene::{Command, Scene},
    };
    use core::ffi::c_void;
    pub mod abi {
        pub const MEMORY_DEFAULT: u8 = 0;
        pub struct Resources {
            pub refresh: extern "C" fn(u8),
        }
    }
    pub struct App {
        pub resources: &'static abi::Resources,
    }
    extern "C" {
        fn refresh(kind: u8);
        fn allocate(bytes: usize) -> *mut u8;
        fn release(p: *mut u8);
    }
    extern "C" fn show(kind: u8) {
        unsafe { refresh(kind) }
    }
    pub fn app() -> Option<&'static App> {
        static RESOURCES: abi::Resources = abi::Resources { refresh: show };
        static APP: App = App {
            resources: &RESOURCES,
        };
        Some(&APP)
    }
    pub mod resources {
        pub struct Buffer(*mut u8);
        impl Buffer {
            pub fn allocate(_: &super::abi::Resources, domain: u8, bytes: usize) -> Option<Self> {
                assert_eq!(domain, 0);
                let p = unsafe { super::allocate(bytes) };
                (!p.is_null()).then_some(Self(p))
            }
            pub fn as_ptr(&self) -> *mut u8 {
                self.0
            }
        }
        impl Drop for Buffer {
            fn drop(&mut self) {
                unsafe { super::release(self.0) }
            }
        }
    }
    #[repr(u8)]
    #[derive(Clone, Copy)]
    pub enum SimpleScreen {
        XtcChapters = 16,
    }
    pub mod scene {
        pub use super::SimpleScreen;
        use super::*;
        pub mod list {
            use super::*;
            type Raw = *mut c_void;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        pub fn wire(scene: &Scene<'_>) -> SceneView {
            SceneView {
                commands: scene.commands.as_ptr(),
                text: core::ptr::null(),
                interactions: core::ptr::null(),
                generation: scene.generation,
                command_count: scene.commands.len() as u16,
                text_len: 0,
                interaction_count: 0,
                refresh: scene.refresh as u8,
                reserved: 0,
            }
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                kind: SimpleScreen,
                value: *const u8,
                len: usize,
                scene: *const SceneView,
                paint: *const crate::xp_ui::ffi::Paint,
                binding: *mut c_void,
            ) -> *mut c_void;
            pub fn xp_native_simple_band_release(owner: *mut c_void);
            fn xp_native_menu_forget(commands: *const Command, count: usize);
        }
        pub fn forget_command_source((commands, count): (*const Command, usize)) {
            unsafe { xp_native_menu_forget(commands, count) }
        }
    }
    pub mod startup {
        pub mod replay {
            use super::super::{
                scene::{
                    self,
                    list::{Replay, Use},
                },
                *,
            };
            use crate::xp_ui::ffi::Paint;
            use core::ptr;
            type Raw = *mut c_void;
            pub type Receipt = [core::mem::MaybeUninit<u64>; 9];
            include!("binding.rs");
            extern "C" {
                pub fn xp_native_simple_current(slot: Raw) -> bool;
            }
        }
    }
    mod chapters {
        use crate::app;
        use crate::xp_ui::{
            ffi::SceneView,
            scene::{Command, Interaction, Refresh},
        };
        use core::{
            cell::{Cell, UnsafeCell},
            ffi::c_void,
            ptr,
        };
        mod cuts;
        mod replay;

        #[repr(C, align(8))]
        struct Bank([Interaction; 32]);
        struct Hits(UnsafeCell<Bank>);
        impl Hits {
            fn get(&self) -> *mut [Interaction; 32] {
                self.0.get().cast()
            }
        }
        #[repr(C)]
        struct Frame {
            owner: *const Chapters,
            label: unsafe extern "C" fn(*const Chapters, u32) -> *const u8,
            shown: Cell<*mut replay::Shown>,
            presented: Cell<u16>,
            commands: UnsafeCell<[Command; 78]>,
            hits: [Hits; 2],
        }
        #[repr(C)]
        struct Chapters(u8);
        extern "C" {
            fn label(owner: *const Chapters, handle: u32) -> *const u8;
            fn published();
        }
        impl Chapters {
            fn publish(&self) {
                unsafe { published() }
            }
            // Row 3 has no name and shows a translated label.
            fn named(&self, handle: u32) -> bool {
                handle != 3
            }
        }
        #[no_mangle]
        unsafe extern "C" fn frame() -> *mut Frame {
            Box::into_raw(Box::new(Frame {
                owner: &Chapters(0),
                label,
                shown: Cell::new(ptr::null_mut()),
                presented: Cell::new(0),
                commands: core::mem::zeroed(),
                hits: core::mem::zeroed(),
            }))
        }
        #[no_mangle]
        unsafe extern "C" fn leave(frame: *mut Frame) {
            (*frame).forget();
            drop(Box::from_raw(frame));
        }
        /// Take the saved cuts, write the new commands, then present them.
        #[no_mangle]
        unsafe extern "C" fn draw(
            frame: &Frame,
            commands: *const Command,
            count: usize,
            bank: usize,
            before: *mut [u8; 64],
        ) -> bool {
            let mut cuts = cuts::Cuts::new();
            frame.take_cuts(&mut cuts);
            before.write(core::mem::transmute_copy(&cuts));
            let arena = &mut *frame.commands.get();
            arena[..count].copy_from_slice(core::slice::from_raw_parts(commands, count));
            let view = SceneView {
                commands: arena.as_ptr(),
                text: ptr::null(),
                interactions: ptr::null(),
                generation: 1,
                command_count: count as u16,
                text_len: 0,
                interaction_count: 0,
                refresh: Refresh::Fast as u8,
                reserved: 0,
            };
            Chapters(0).present(frame, &view, bank, &mut cuts)
        }
        #[no_mangle]
        unsafe extern "C" fn commands(frame: &Frame) -> *const Command {
            frame.commands.get().cast()
        }
        #[no_mangle]
        unsafe extern "C" fn bank(frame: &Frame, index: usize) -> *mut c_void {
            frame.hits[index].get().cast()
        }
    }
}
