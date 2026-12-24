//! The Wi-Fi list that stays on the panel while the screen after it opens. The visit has ended by
//! then, so the rows, the labels and the frame's texts are kept here.
use super::{
    new_picker, replay,
    wifi_owner::{PresentedText, SavedView},
    Child, Global, Wifi,
};
use crate::app::{
    scene::{
        kept::{self, Head},
        list::{
            memo::{self, Kept},
            Use,
        },
    },
    startup::replay::xp_native_simple_current,
};
use alloc::{boxed::Box, vec::Vec};
use core::ffi::c_void;
use xp_ui::scene::Command;

extern crate alloc;
type Raw = *mut c_void;

struct Rows {
    text: PresentedText,
    view: Box<SavedView<Global>>,
}

static LIST: kept::Operations = kept::Operations {
    rows: xp_wifi_kept_rows,
    destroy: xp_wifi_kept_destroy,
};

/// Called at exit with the render lock held. A frame that is not displayed keeps nothing.
pub(super) unsafe fn keep(wifi: &Wifi) {
    let shown = replay::slot(wifi);
    if !xp_native_simple_current(shown.cast()) {
        return;
    }
    let memo = &(*shown).memo;
    // A refused copy of the view keeps the live list, whose exit then forgets it.
    let Some(view) = wifi.take_saved_view(memo.receipt.commands.into()) else {
        return;
    };
    memo::keep(memo, &LIST, || Rows {
        text: wifi.kept_text(),
        view,
    });
}

// The new visit and the row layout leave the stack before the picture is recorded.
#[inline(never)]
fn build(rows: &Rows, count: usize) -> Option<(Box<Wifi>, Vec<Command>)> {
    let mut commands = Vec::<Command>::new();
    commands.try_reserve_exact(count).ok()?;
    commands.resize(count, Command::default());
    // The temporary owner never enters Wi-Fi. It lends labels until the rows are frozen.
    let owner = new_picker(Child::Settings)?;
    let used = owner.rebuild_saved_view(&rows.view, &rows.text, &mut commands)?;
    commands.truncate(used);
    Some((owner, commands))
}

unsafe fn rebuild(picture: &Kept<Rows>, out: Raw) -> bool {
    let (rows, memo) = (&picture.operands, &picture.memo);
    let Some((owner, commands)) = build(rows, memo.receipt.commands.into()) else {
        return false;
    };
    replay::freeze(&owner, &rows.text, memo, &commands, out).is_ok()
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    memo::lend(head, visit, context, out, rebuild)
}

#[no_mangle]
unsafe extern "C" fn xp_wifi_kept_destroy(head: *mut Head) {
    kept::destroy::<Kept<Rows>>(head)
}
