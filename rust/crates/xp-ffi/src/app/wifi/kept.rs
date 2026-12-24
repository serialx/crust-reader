//! The Wi-Fi list that stays on the panel while the screen after it opens. The visit has ended by
//! then, so the rows, the labels and the frame's texts are kept here.
use super::{
    new_picker,
    replay::{xp_native_wifi_loan, xp_wifi_replay},
    wifi_owner::{PresentedText, SavedView},
    Child, Global, SceneView, Wifi,
};
use crate::app::{
    scene::{
        self,
        kept::{self, Head},
        kept_list::{self, Picture},
        list::Use,
        SimpleScreen,
    },
    startup::replay::{Binding, Delivery},
};
use alloc::{boxed::Box, vec::Vec};
use core::{ffi::c_void, ptr};
use xp_ui::scene::Command;

extern crate alloc;
type Raw = *mut c_void;

/// The text follows the receipt, as in WifiPresentation.
#[repr(C)]
struct Shown {
    text: PresentedText,
    view: Box<SavedView<Global>>,
}

static LIST: kept::Operations = kept::Operations {
    rows: xp_wifi_kept_rows,
    destroy: xp_wifi_kept_destroy,
};

/// Called at exit with the render lock held. A frame that is not displayed keeps nothing.
pub(super) unsafe fn keep(wifi: &Wifi) {
    let mut slot = ptr::null_mut();
    let owner = ptr::from_ref(wifi).cast_mut().cast();
    let used = xp_native_wifi_loan(owner, xp_wifi_replay, &mut slot);
    if used == 0 || slot != wifi.presentation_storage() {
        return;
    }
    // A refused copy of the view keeps the live list, whose exit then forgets it.
    let Some(view) = wifi.take_saved_view(used.into()) else {
        return;
    };
    let text = slot.cast::<Picture<PresentedText>>();
    kept_list::keep(slot, &LIST, || Shown {
        text: (*text).operands,
        view,
    });
}

// The new visit and the row layout leave the stack before the picture is recorded.
#[inline(never)]
fn build(shown: &Shown, count: usize) -> Option<(Box<Wifi>, Vec<Command>)> {
    let mut commands = Vec::<Command>::new();
    commands.try_reserve_exact(count).ok()?;
    commands.resize(count, Command::default());
    // The temporary owner never enters Wi-Fi. It lends labels until the rows are frozen.
    let owner = new_picker(Child::Settings)?;
    let used = owner.rebuild_saved_view(&shown.view, &shown.text, &mut commands)?;
    commands.truncate(used);
    Some((owner, commands))
}

unsafe fn rebuild(picture: &Picture<Shown>, out: Raw) -> bool {
    let Some((owner, commands)) = build(&picture.operands, picture.commands().into()) else {
        return false;
    };
    let view = SceneView {
        commands: commands.as_ptr(),
        generation: 1,
        command_count: commands.len() as u16,
        ..core::mem::zeroed()
    };
    picture.with_owner(ptr::from_ref(&*owner).cast_mut().cast(), || {
        let mut rows = Delivery {
            visit: None,
            context: ptr::null_mut(),
            out,
            repeat: false,
            delivered: false,
        };
        let mut binding = Binding {
            slot: picture.slot(),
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
    })
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    kept_list::lend(head, visit, context, out, rebuild)
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_kept_destroy(head: *mut Head) {
    kept::destroy::<Picture<Shown>>(head)
}
