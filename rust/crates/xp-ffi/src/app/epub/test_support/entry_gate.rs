extern crate alloc;

use super::super::{abi, app_abi, EpubSession};
use alloc::boxed::Box;
use core::{ffi::c_void, ptr::NonNull};

#[repr(C)]
pub struct Observation {
    anchor_ms: u32,
    duration: u32,
    refresh_counter: i32,
    ready: u8,
    frame_present: u8,
    rendered: u8,
    scene_failed: u8,
    refresh_requests: u8,
    pending_forward: u8,
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_entry_gate_create_legacy_book(
    native: *mut c_void,
    popup: *mut c_void,
    leaves: *const abi::XpEpubLeaves,
    runtime: *const app_abi::Runtime,
    resources: *const app_abi::Resources,
    legacy_book: &'static super::legacy_book::LegacyBookServices,
) -> *mut c_void {
    let Some(mut owner) =
        EpubSession::try_new(b"/gate.epub", false, 7, &*leaves, &*runtime, &*resources)
    else {
        return core::ptr::null_mut();
    };
    owner.book_factory = super::super::session_book::Factory::Legacy(legacy_book);
    owner.legacy_children.set(Some(legacy_book.children));
    owner.legacy_pages.set(Some(&legacy_book.section.page));
    let state = owner.state.get_mut();
    state.base.refresh_counter = 7;
    state.base.session.anchor_ms = 123;
    state.base.session.duration = 456;
    state.base.session.pending_forward = true;
    state.base.refresh_requests = 1;
    state.scene_gate.failed = true;
    let guarded = owner.guarded.get_mut();
    guarded.native = Some(NonNull::new(native).expect("fixture native"));
    guarded
        .slots
        .failure_popup
        .set(Some(NonNull::new(popup).expect("fixture popup")));
    Box::into_raw(owner).cast()
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_entry_gate_destroy(owner: *mut c_void) {
    let mut owner = Box::from_raw(owner.cast::<EpubSession>());
    let guarded = owner.guarded.get_mut();
    assert!(guarded.slots.active_frame.get().is_none());
    assert!(guarded.slots.book.get().is_none() && guarded.section.is_none());
    // The host owns both physical handles.
    guarded.native = None;
    guarded.slots.failure_popup.set(None);
    drop(owner);
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_entry_gate_load(owner: *mut c_void) -> u8 {
    u8::from((&*owner.cast::<EpubSession>()).entry_load_book())
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_entry_gate_render(owner: *mut c_void) -> u8 {
    u8::from((&*owner.cast::<EpubSession>()).render())
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_entry_gate_observe(
    owner: *mut c_void,
    out: *mut Observation,
) {
    let owner = &*owner.cast::<EpubSession>();
    *out = owner.model(|state| Observation {
        anchor_ms: state.base.session.anchor_ms,
        duration: state.base.session.duration,
        refresh_counter: state.base.refresh_counter,
        ready: u8::from(state.ready),
        frame_present: u8::from(owner.guarded.fixture().slots.active_frame.get().is_some()),
        rendered: u8::from(state.base.rendered),
        scene_failed: u8::from(state.scene_gate.failed),
        refresh_requests: state.base.refresh_requests,
        pending_forward: u8::from(state.base.session.pending_forward),
    });
}
