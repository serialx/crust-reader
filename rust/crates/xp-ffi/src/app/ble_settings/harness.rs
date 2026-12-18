//! The host radio fixture drives the same owner with a fake input frame and
//! observes row snapshots between transitions. No harness symbol ships.
use super::*;
#[no_mangle]
unsafe extern "C" fn xp_test_ble_open() -> *mut Editor {
    let Some(owner) = create(crate::app::app().unwrap()) else {
        return ptr::null_mut();
    };
    owner.enter();
    Box::into_raw(owner)
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_close(raw: *mut Editor) {
    let owner = Box::from_raw(raw);
    owner.exit()
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_loop(owner: &Editor, suppressed: bool) {
    if suppressed {
        owner.model.with(|m| {
            m.gate.reject();
            m.gate.publish(true);
        });
    }
    owner.input()
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_activate(owner: &Editor, index: i32) {
    owner.activate(index)
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_back(owner: &Editor) {
    owner.back()
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_clear(owner: &Editor, index: i32) {
    owner.clear(index)
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_select(owner: &Editor, index: i32) {
    owner
        .model
        .with(|m| list::select(&mut m.state, index, (*owner.bank.get()).list.count));
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_rows(
    owner: &Editor,
    status: *mut *const core::ffi::c_char,
) -> *const list::DataRow {
    let bank = &*owner.bank.get();
    status.write(bank.status);
    bank.list.rows
}

// Stop at the action boundary for the mapped input oracle. The radio oracle
// instead uses open/loop above and exercises real activation and persistence.
#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Actions {
    pub activated: i32,
    pub cleared: i32,
    pub selected: i32,
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_input_new() -> *mut Editor {
    let owner = create(crate::app::app().unwrap()).unwrap();
    (*owner.bank.get()).list.count = 8;
    owner.model.with(|m| {
        m.hits.first_row = xp_ui::scene::Rect {
            x: 0,
            y: 0,
            w: 100,
            h: 20,
        };
        m.hits.count = 8;
        m.hits.uniform = 1;
        m.ready = true;
    });
    Box::into_raw(owner)
}
#[no_mangle]
unsafe extern "C" fn xp_test_ble_input(
    owner: &Editor,
    view: u8,
    disabled: u32,
    paint: i32,
) -> Actions {
    (*owner.screen.get()).model.view = view;
    owner.model.with(|m| {
        m.hits.disabled = disabled;
        if paint < 0 {
            m.gate.reject();
            m.ready = false
        }
        if paint > 0 {
            m.gate.publish(true);
            m.ready = true
        }
    });
    owner.observed.set(Some(Actions {
        activated: -1,
        cleared: -1,
        selected: -1,
    }));
    owner.list_input();
    Actions {
        selected: owner.model.with(|m| m.state.selected),
        ..owner.observed.take().unwrap()
    }
}

// Simulate resuming this child under another visit ID.
#[no_mangle]
unsafe extern "C" fn xp_test_ble_resumed(owner: &Editor) {
    owner
        .visit
        .set(owner.app.navigation.visit().wrapping_sub(1));
}
