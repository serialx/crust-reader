//! The render lock pins the canvas and its completed command bank through delivery.
use super::*;
use crate::app::{
    scene::{self, list::Use, SimpleScreen},
    startup::replay::{Binding, Delivery},
};
use xp_ui::scene::Command;

extern "C" {
    fn xp_update_loan(canvas: Raw, commands: *mut *const Command, fonts: *mut bool) -> u16;
}

// The native list service copies only the canvas and replay function into
// the receipt. A delivery borrows the same commands without installing them.
pub(super) unsafe fn prepare(canvas: Raw, view: &SceneView, delivery: *mut Delivery) -> Raw {
    let mut binding = Binding {
        slot: canvas,
        replay: xp_update_replay,
        delivery,
    };
    scene::xp_native_simple_band_prepare(
        SimpleScreen::Update,
        ptr::null(),
        0,
        view,
        ptr::null(),
        ptr::from_mut(&mut binding).cast(),
    )
}

#[no_mangle]
unsafe extern "C" fn xp_update_replay(
    canvas: Raw,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    if canvas.is_null() || visit.is_some() != out.is_null() {
        return false;
    }
    xp_update_lock(canvas);
    let _guard = Lock(canvas);
    let mut view: SceneView = mem::zeroed();
    let mut fonts = false;
    view.command_count = xp_update_loan(canvas, &mut view.commands, &mut fonts);
    if view.command_count == 0 {
        return false;
    }
    view.generation = 1;
    let mut rows = Delivery {
        visit,
        context,
        out,
        repeat: repeat && !out.is_null(),
        delivered: false,
    };
    prepare(canvas, &view, &mut rows);
    if fonts {
        xp_update_unlend(canvas);
    }
    rows.delivered
}
