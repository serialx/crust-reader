#![allow(dead_code)]
extern crate self as xp_ui;
mod scene;
use core::{ffi::c_void, mem, ptr};
use scene::Command;
type Raw = *mut c_void;
struct Lock(Raw);
#[repr(C)]
struct SceneView {
    commands: *const Command,
    text: *const u8,
    interactions: Raw,
    generation: u32,
    command_count: u16,
    tail: [u16; 3],
}
mod app {
    use super::{mem, ptr, xp_update_lock, xp_update_unlend, Lock, Raw, SceneView};
    mod replay;
    #[no_mangle]
    unsafe extern "C" fn record(canvas: Raw, view: &SceneView) -> Raw {
        replay::prepare(canvas, view, ptr::null_mut())
    }
    pub mod scene {
        use super::super::*;
        pub mod list {
            use super::*;
            pub type Use = Option<unsafe extern "C" fn(Raw, Raw)>;
            pub type Replay = unsafe extern "C" fn(Raw, Use, Raw, Raw, bool) -> bool;
        }
        #[repr(u8)]
        pub enum SimpleScreen {
            Update = 19,
        }
        extern "C" {
            pub fn xp_native_simple_band_prepare(
                screen: SimpleScreen,
                value: *const u8,
                length: usize,
                view: *const SceneView,
                paint: *const u8,
                operands: Raw,
            ) -> Raw;
        }
    }
    pub mod startup {
        pub mod replay {
            use crate::{app::scene::list::*, Raw};
            include!("binding.rs");
        }
    }
}
extern "C" {
    fn xp_update_lock(c: Raw);
    fn xp_update_unlock(c: Raw);
    fn xp_update_unlend(c: Raw);
}
const OTA: u8 = 0;
const SD: u8 = 1;
const FONTS: u8 = 2;
struct State {
    kind: u8,
    processed: u32,
    last_percent: u32,
}
include!("checks.rs");

#[no_mangle]
extern "C" fn check_progress() {
    let commands = [Command::default(); 4];
    let base = commands.as_ptr();
    let slot = ptr::from_ref(&commands[2]).cast();
    let fallback = ptr::from_ref(&base).cast();
    for p in [slot, fallback] {
        assert_eq!(progress_receipt(p, fallback, base, 4), p);
    }
    assert!(progress_receipt(base.cast(), fallback, base, 4).is_null());
    assert!(progress_receipt(slot, fallback, base, 1).is_null());
    assert!(progress_receipt(slot, fallback, ptr::null(), 4).is_null());
    for kind in [OTA, SD, FONTS, 3] {
        for processed in [0, 1] {
            for last_percent in [100, 101] {
                let s = State {
                    kind,
                    processed,
                    last_percent,
                };
                assert_eq!(
                    repeat_progress(&s),
                    [
                        last_percent == 100,
                        last_percent == 100,
                        processed == 1,
                        false
                    ][kind as usize]
                );
            }
        }
    }
}
