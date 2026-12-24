//! The radio may change while the completed view remains on screen. Keep
//! its labels with the receipt and borrow only the used commands on replay.
use super::{wifi_owner::PresentedText, Paint, SceneView, Wifi};
use crate::app::{
    scene::{
        self,
        list::{Replay, Use},
        SimpleScreen,
    },
    startup::replay::{Binding, Delivery},
};
use core::{ffi::c_void, ptr};

type Raw = *mut c_void;

extern "C" {
    /// The command count and the receipt of the displayed frame of `owner`. Zero if it shows none.
    pub(super) fn xp_native_wifi_loan(owner: Raw, expected: Replay, slot: *mut Raw) -> u16;
}

#[cfg(not(feature = "simple-band-compare"))]
pub(super) unsafe fn prepare(view: &SceneView, count: *const u8, resources: &Paint) -> Raw {
    scene::xp_native_simple_band_prepare(
        SimpleScreen::Wifi,
        count,
        0,
        view,
        resources,
        ptr::null_mut(),
    )
}

// A missing snapshot still permits painting, but cannot publish a replay.
#[no_mangle]
unsafe extern "C" fn xp_wifi_capture_text(
    owner: &Wifi,
    out: *mut PresentedText,
    replay: *mut Replay,
) -> Raw {
    let Some(text) = owner.snapshot_text() else {
        return ptr::null_mut();
    };
    out.write(text);
    replay.write(xp_wifi_replay);
    owner.presentation_storage()
}

#[cfg(not(feature = "simple-band-compare"))]
impl Drop for super::Painted<'_> {
    fn drop(&mut self) {
        extern "C" {
            fn xp_native_wifi_commit(frame: Raw, slot: *mut Raw) -> Raw;
            fn xp_native_simple_current(slot: Raw) -> bool;
            fn xp_native_wifi_relocate(slot: Raw, next: Raw);
        }
        let Some(frame) = self.native else { return };
        // Model publication has copied the hits. Only a complete upload can
        // make its own temporary record current, even with the same owner.
        unsafe {
            let mut slot = ptr::null_mut();
            let next = xp_native_wifi_commit(frame.as_ptr(), &mut slot);
            if !slot.is_null() && xp_native_simple_current(next) {
                xp_native_wifi_relocate(slot, next);
            }
            scene::xp_native_simple_band_release(frame.as_ptr());
        }
    }
}

#[no_mangle]
pub(super) unsafe extern "C" fn xp_wifi_replay(
    owner: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if owner.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    let mut slot = ptr::null_mut();
    let command_count = xp_native_wifi_loan(owner, xp_wifi_replay, &mut slot);
    if command_count == 0 {
        return false;
    }
    let wifi = &*owner.cast::<Wifi>();
    let Some(commands) = wifi.presented_commands(command_count) else {
        return false;
    };
    if slot != wifi.presentation_storage() {
        return false;
    }
    let view = SceneView {
        commands,
        generation: 1,
        command_count,
        ..core::mem::zeroed()
    };
    // Repeat capture defers pixels until the radio has been torn down.
    // A failed copy must return failure without attempting a live freeze.
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat: repeat && !out.is_null(),
        delivered: false,
    };
    let mut binding = Binding {
        slot,
        replay: xp_wifi_replay,
        delivery: &mut rows,
    };
    scene::xp_native_simple_band_prepare(
        SimpleScreen::Wifi,
        ptr::null(),
        0,
        &view,
        ptr::null(),
        ptr::from_mut(&mut binding).cast(),
    );
    rows.delivered
}
