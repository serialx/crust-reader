#![allow(dead_code)]
extern crate self as xp_ui;
mod scene;
mod model {
    #[repr(C)]
    pub struct ListState {
        pub selected: i32,
    }
}
mod app {
    use super::scene::{Command, Refresh, Scene};
    use core::{ffi::c_void, mem::MaybeUninit, ptr};
    mod abi {
        #[derive(Clone, Copy)]
        #[repr(C)]
        pub struct Text {
            pub data: *const u8,
            pub len: usize,
        }
    }
    #[repr(u8)]
    #[derive(Clone, Copy)]
    enum SimpleScreen {
        SettingsRoot = 1,
        NetworkModes = 2,
        Transfer = 18,
    }
    mod scene {
        pub(super) use super::*;
        pub mod list {
            use super::*;
            type Raw = *mut c_void;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        #[repr(C)]
        pub struct View {
            commands: *const Command,
            text: *const u8,
            interactions: *const c_void,
            generation: u32,
            count: u16,
            rest: [u16; 3],
        }
        pub fn wire(scene: &Scene<'_>) -> View {
            View {
                commands: scene.commands.as_ptr(),
                text: ptr::null(),
                interactions: ptr::null(),
                generation: scene.generation,
                count: scene.commands.len() as u16,
                rest: [0; 3],
            }
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                kind: SimpleScreen,
                title: *const u8,
                len: usize,
                scene: &View,
                paint: &Paint,
                owner: *mut c_void,
            ) -> *mut c_void;
        }
    }
    #[repr(C)]
    struct Paint {
        context: *mut c_void,
        clear: Option<extern "C" fn()>,
        text: Option<extern "C" fn()>,
        resource_valid: Option<extern "C" fn(*mut c_void, u32, u32) -> u8>,
        resource: Option<extern "C" fn()>,
    }
    #[path = "../replay.rs"]
    mod replay;
    use core::ffi::c_char;
    mod startup {
        pub(super) use super::replay;
    }
    #[repr(C)]
    struct Progress([u16; 12]);
    include!("labels.rs");
    #[path = "../transfer.rs"]
    mod transfer;
    #[no_mangle]
    unsafe extern "C" fn bind_transfer(
        slot: *mut [u64; 32],
        labels: *const Labels,
        commands: *const Command,
        used: usize,
    ) -> replay::Binding {
        transfer::record(slot, &*labels, core::slice::from_raw_parts(commands, used))
    }
    #[no_mangle]
    unsafe extern "C" fn bind_menu(
        commands: *mut Command,
        used: usize,
        spare: *mut Command,
        count: usize,
        network: *mut c_void,
        labels: *const [*const core::ffi::c_char; 6],
        out: *mut replay::Binding,
    ) -> bool {
        let Some(b) = replay::menu::record(commands, used, spare, count, network, *labels) else {
            return false;
        };
        out.write(b);
        true
    }
    #[no_mangle]
    unsafe extern "C" fn freeze_network(slot: *mut c_void, network: *mut c_void, commands: *const Command, count: usize, out: *mut c_void) -> bool {
        replay::menu::freeze_network(slot, network, core::slice::from_raw_parts(commands, count), out)
    }
}
