//! The transfer menu that stays on the panel while the screen after "Join network" or Back opens.
//! The selector and its commands have ended by then. The viewport rebuilds them.
use super::{app, xp_mode_rows_create, xp_mode_rows_destroy, Labels, XP_NETWORK_MODES_PHYSICAL};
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
use core::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};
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

struct ModeList(NonNull<c_void>);
impl Drop for ModeList {
    fn drop(&mut self) {
        unsafe { xp_mode_rows_destroy(self.0.as_ptr()) }
    }
}

unsafe fn rebuild(picture: &Kept<ListState>, out: Raw) -> bool {
    let (Some(app), Some(modes)) = (app(), NonNull::new(xp_mode_rows_create()).map(ModeList))
    else {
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
    menu::freeze_network(app, &picture.memo, modes.0.as_ptr(), &commands, out).is_ok()
}

// The layout and the labels leave the stack before the picture is recorded.
#[inline(never)]
unsafe fn build(
    app: &super::App,
    modes: &ModeList,
    mut shown: ListState,
    commands: &mut [Command],
) -> Option<usize> {
    let mut layout = MaybeUninit::uninit();
    (XP_NETWORK_MODES_PHYSICAL.layout)(modes.0.as_ptr(), layout.as_mut_ptr());
    let rows = (XP_NETWORK_MODES_PHYSICAL.rows)(modes.0.as_ptr());
    shown.pending_scroll = 0;
    shown.follow = 0;
    let labels = &mut Labels {
        rows: &rows,
        app: app.resources,
    };
    let (_, used) = xp_ui::network::modes::build(
        commands,
        &mut Default::default(),
        shown,
        layout.assume_init(),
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
