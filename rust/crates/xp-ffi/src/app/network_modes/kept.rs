//! The transfer menu that stays on the panel while the screen after "Join network" or Back opens.
//! The selector and its commands have ended by then. The viewport rebuilds them.
use super::{app, Labels, ModeRows};
use crate::app::{
    scene::{
        kept::{self, Head},
        list::{
            memo::{self, Kept},
            Use,
        },
    },
    startup::replay::{menu, xp_native_simple_current},
};
use alloc::vec::Vec;
use core::ffi::c_void;
use xp_ui::{model::ListState, scene::Command};

extern crate alloc;
type Raw = *mut c_void;

static MENU: kept::Operations = kept::Operations {
    rows: xp_modes_kept_rows,
    destroy: xp_modes_kept_destroy,
};

/// Called at exit with the render lock held. A menu that is not displayed keeps nothing.
pub(super) unsafe fn keep(commands: *const Command, recorded: u8, state: ListState) {
    // The menu follows the painted commands (startup/replay/menu.rs).
    let slot = commands.wrapping_add(recorded.into()).cast_mut().cast();
    if recorded != 0 && xp_native_simple_current(slot) {
        memo::keep(menu::memo(slot), &MENU, || state);
    }
}

unsafe fn rebuild(picture: &Kept<ListState>, out: Raw) -> bool {
    let Some(app) = app() else {
        return false;
    };
    let Some(modes) = ModeRows::snapshot(app) else {
        return false;
    };
    let mut commands = Vec::<Command>::new();
    if commands.try_reserve_exact(24).is_err() {
        return false;
    }
    commands.resize(24, Command::default());
    let Some(used) = build(app, &modes, picture.operands, &mut commands) else {
        return false;
    };
    commands.truncate(used);
    menu::freeze_network(app, &picture.memo, *modes, &commands, out).is_ok()
}

// The layout and the labels leave the stack before the picture is recorded.
#[inline(never)]
fn build(
    app: &super::App,
    rows: &ModeRows,
    mut shown: ListState,
    commands: &mut [Command],
) -> Option<usize> {
    let mut layout = Default::default();
    crate::app::settings::sample_layout(&mut layout);
    shown.pending_scroll = 0;
    shown.follow = 0;
    let labels = &mut Labels {
        rows,
        app: app.resources,
    };
    let (_, used) = xp_ui::network::modes::build(
        commands,
        &mut Default::default(),
        shown,
        layout,
        labels,
        rows.count,
    )
    .ok()?;
    Some(used)
}

#[no_mangle]
unsafe extern "C" fn xp_modes_kept_rows(
    head: *mut Head,
    visit: Use,
    context: Raw,
    out: Raw,
    _: bool,
) -> bool {
    memo::lend(head, visit, context, out, rebuild)
}

#[no_mangle]
unsafe extern "C" fn xp_modes_kept_destroy(head: *mut Head) {
    kept::destroy::<Kept<ListState>>(head)
}
