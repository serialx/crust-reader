#![no_std]
#![allow(dead_code)]
extern crate self as xp_ui;
#[path = "commands.rs"]
mod scene;

mod text {
    use crate::scene::Command;
    use core::{cell::UnsafeCell, ffi::c_void, mem::MaybeUninit, ptr};
    type Raw = *mut c_void;
    const HEADER: u32 = 0x80000001;
    const FOOTER: u32 = HEADER + 1;
    const PREVIEW: u32 = 0x80000020;
    #[repr(C)]
    struct SceneView {
        commands: *const Command,
        text: *const u8,
        interactions: *const c_void,
        generation: u32,
        command_count: u16,
        text_len: u16,
        interaction_count: u16,
        refresh: u8,
        reserved: u8,
    }
    #[repr(C)]
    struct Paint {
        context: Raw,
        clear: Option<unsafe extern "C" fn()>,
        text: Option<unsafe extern "C" fn()>,
        resource_valid: Option<unsafe extern "C" fn(Raw, u32, u32) -> u8>,
        resource: Option<unsafe extern "C" fn()>,
    }
    mod scene {
        use super::*;
        pub mod list {
            use super::*;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        #[repr(u8)]
        pub enum SimpleScreen {
            TextSettings = 12,
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                args: *const u8,
                n: usize,
                view: &SceneView,
                paint: &Paint,
                storage: Raw,
            ) -> Raw;
            fn forget(slot: Raw);
        }
        pub fn forget_command_source((slot, _): (Raw, u8)) {
            unsafe { forget(slot) }
        }
    }
    mod text_settings {
        pub mod preview {
            use super::super::*;
            use crate::scene::Rect;
            #[repr(C)]
            pub struct Ops {
                pub layout: unsafe extern "C" fn(Raw, Rect) -> *mut u8,
                pub record: unsafe extern "C" fn(
                    Raw,
                    Raw,
                    *const u8,
                    usize,
                    Raw,
                    Rect,
                    u8,
                    Raw,
                    unsafe extern "C" fn(Raw) -> bool,
                ) -> bool,
            }
            extern "C" {
                pub fn layout(sample: Raw, rect: Rect) -> *mut u8;
                pub fn record(
                    key: Raw,
                    geometry: Raw,
                    data: *const u8,
                    n: usize,
                    plan: Raw,
                    clip: Rect,
                    orientation: u8,
                    context: Raw,
                    caption: unsafe extern "C" fn(Raw) -> bool,
                ) -> bool;
            }
        }
    }
    struct Rendering {
        tab: u8,
    }
    struct Theme {
        spacing: i16,
    }
    struct Layout {
        theme: Theme,
        preview_padding: i16,
    }
    struct Frame {
        rendering: Rendering,
        caption: &'static [u8],
        commands: [Command; 3],
        layout: Layout,
    }
    struct Owner {
        frame: UnsafeCell<Frame>,
        scratch: UnsafeCell<[u64; 24]>,
        native: UnsafeCell<u64>,
    }
    struct Label {
        data: *const u8,
    }
    impl Owner {
        fn text(&self, _: u32) -> Option<Label> {
            Some(Label {
                data: c"עברית 12".as_ptr().cast(),
            })
        }
    }
    extern "C" {
        fn publish_hits(owner: Raw);
        fn exercise(owner: Raw);
    }
    #[path = "../replay.rs"]
    mod replay;
    include!("owner.rs");

    #[no_mangle]
    unsafe extern "C" fn set_tab(owner: &Owner, tab: u8) {
        (*owner.frame.get()).rendering.tab = tab;
    }

    #[no_mangle]
    unsafe extern "C" fn show(owner: &Owner) -> bool {
        owner.forget();
        (*owner.scratch.get()).fill(0x1234);
        let frame = &*owner.frame.get();
        let view = SceneView {
            commands: frame.commands.as_ptr(),
            text: ptr::null(),
            interactions: ptr::null(),
            generation: 3,
            command_count: 3,
            text_len: 0,
            interaction_count: 0,
            refresh: 1,
            reserved: 0,
        };
        replay::prepare(owner, 37, &view, &owner.paint(), ptr::null())
    }

    #[no_mangle]
    unsafe extern "C" fn check(commands: *const [Command; 3]) {
        let owner = Owner {
            frame: UnsafeCell::new(Frame {
                rendering: Rendering { tab: 2 },
                caption: "עברית 12\0".as_bytes(),
                commands: *commands,
                layout: Layout {
                    theme: Theme { spacing: 4 },
                    preview_padding: 8,
                },
            }),
            scratch: UnsafeCell::new([0; 24]),
            native: UnsafeCell::new(0),
        };
        exercise(ptr::from_ref(&owner).cast_mut().cast());
        owner.forget();
    }
}
