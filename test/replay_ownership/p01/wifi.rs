//! Run the firmware release guard and replay against the native renderer fixture.
use core::{ffi::c_void, ptr::NonNull};

type Raw = *mut c_void;
type Paint = u8;
mod wifi_owner {
    pub type PresentedText = u32;
}
#[repr(C)]
struct Wifi {
    slot: Raw,
    commands: *const u8,
    capacity: usize,
    label: u32,
}
impl Wifi {
    fn snapshot_text(&self) -> Option<u32> {
        (self.label != 0).then_some(self.label)
    }
    fn presentation_storage(&self) -> Raw {
        self.slot
    }
    fn presented_commands(&self, count: u16) -> Option<*const u8> {
        (usize::from(count) <= self.capacity).then_some(self.commands)
    }
}
#[repr(C)]
struct SceneView {
    commands: *const u8,
    text: Raw,
    interactions: Raw,
    generation: u32,
    command_count: u16,
    tail: [u16; 3],
}
struct Painted<'a> {
    native: Option<NonNull<c_void>>,
    _view: core::marker::PhantomData<&'a SceneView>,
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
        Wifi = 4,
    }
    extern "C" {
        pub fn xp_native_simple_band_prepare(
            screen: SimpleScreen,
            title: *const u8,
            length: usize,
            view: *const SceneView,
            paint: *const Paint,
            operands: Raw,
        ) -> Raw;
        pub fn xp_native_simple_band_release(frame: Raw);
    }
}
mod startup {
    pub mod replay {
        use super::super::{scene::list::*, Raw};
        include!("binding.rs");
    }
}
mod replay;
#[no_mangle]
extern "C" fn finish(frame: Raw) {
    drop(Painted {
        native: NonNull::new(frame),
        _view: core::marker::PhantomData,
    });
}
