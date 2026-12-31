extern crate alloc;

use super::super::{
    abi, app_abi,
    state::{Overlay, Position},
    EpubSession,
};
use super::OverlayViewHooks;
use alloc::boxed::Box;
use core::{ffi::c_void, ptr::NonNull};

#[repr(C)]
pub struct OverlayViewSeed {
    pub native: *mut c_void,
    pub book: *mut c_void,
    pub section: *mut c_void,
    pub toolbar: *mut c_void,
    pub context: *mut c_void,
    pub spine: i32,
    pub page: i32,
    pub focus: i32,
    pub index: i32,
    pub overlay: u8,
    pub cursor: u8,
    pub dense: u8,
    pub more_count: u8,
    pub real_values: u8,
    pub more_actions: [u8; 19],
    pub chapter: unsafe extern "C" fn(*mut c_void, app_abi::TextSink, *mut c_void) -> u8,
    pub text_name: unsafe extern "C" fn(*mut c_void, i32, app_abi::TextSink, *mut c_void) -> u8,
    pub text_value: unsafe extern "C" fn(*mut c_void, i32, app_abi::TextSink, *mut c_void) -> u8,
    pub more_name: unsafe extern "C" fn(*mut c_void, i32, app_abi::TextSink, *mut c_void) -> u8,
    pub more_value: unsafe extern "C" fn(*mut c_void, i32, app_abi::TextSink, *mut c_void) -> u8,
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_overlay_view_create_legacy_book(
    seed: *const OverlayViewSeed,
    leaves: *const abi::XpEpubLeaves,
    runtime: *const app_abi::Runtime,
    resources: *const app_abi::Resources,
    legacy_book: &'static super::legacy_book::LegacyBookServices,
) -> *mut c_void {
    let seed = &*seed;
    assert!(seed.more_count <= 19);
    let Some(mut owner) = EpubSession::try_new(b"", false, 3, &*leaves, &*runtime, &*resources)
    else {
        return core::ptr::null_mut();
    };
    owner.book_factory = super::super::session_book::Factory::Legacy(legacy_book);
    owner.legacy_children.set(Some(legacy_book.children));
    owner.legacy_pages.set(Some(&legacy_book.section.page));
    let state = owner.state.get_mut();
    state.ready = true;
    state.current = Position {
        spine: seed.spine,
        page: seed.page,
    };
    state.overlay = match seed.overlay {
        0 => Overlay::Page,
        1 => Overlay::Toolbar,
        2 => Overlay::Contents,
        3 => Overlay::Text,
        4 => Overlay::More,
        _ => panic!("fixture overlay"),
    };
    state.panel_cursor = seed.cursor != 0;
    state.panel_dense = seed.dense != 0;
    state.focused_tool = seed.focus;
    state.panel_index = seed.index;
    state.facts.book = !seed.book.is_null();
    let guarded = owner.guarded.get_mut();
    guarded.native = NonNull::new(seed.native);
    guarded.section =
        super::legacy_section::SectionSlot::legacy(seed.section, &legacy_book.section);
    guarded.toolbar = NonNull::new(seed.toolbar).map(super::super::children::ToolbarSlot::Legacy);
    guarded.slots.more_actions.set(seed.more_actions);
    guarded.slots.more_count.set(seed.more_count);
    if seed.real_values == 0 {
        owner.overlay_view_hooks = Some(OverlayViewHooks {
            context: seed.context,
            chapter: seed.chapter,
            text_name: seed.text_name,
            text_value: seed.text_value,
            more_name: seed.more_name,
            more_value: seed.more_value,
        });
    }
    let access = owner.borrowed_resources();
    owner.publish_section(&access);
    drop(access);
    super::super::session_book::publish_legacy_fixture(owner, seed.book, legacy_book)
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_overlay_view_destroy(raw: *mut c_void) {
    let mut owner = Box::from_raw(raw.cast::<EpubSession>());
    let access = owner.borrowed_resources();
    owner.drop_section(&access);
    drop(access);
    // The enclosing physical fixture owns the book, toolbar and native root.
    owner.discard_legacy_fixture();
    let guarded = owner.guarded.get_mut();
    guarded.toolbar = None;
    guarded.native = None;
    drop(owner);
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_overlay_view_render(raw: *mut c_void) {
    let owner = &*raw.cast::<EpubSession>();
    let access = owner.borrowed_resources();
    owner.render_overlay(&access);
}

#[no_mangle]
pub unsafe extern "C" fn xp_epub_test_overlay_scene_ready(raw: *const c_void) -> u8 {
    let owner = unsafe { &*raw.cast::<EpubSession>() };
    u8::from(owner.model(|state| !state.scene_gate.failed))
}
