//! The screen services below a dictionary publication. The host test replaces this module.
use super::{publication::Loan, redraw};
#[cfg(target_os = "none")]
use crate::app::epub::{option_popup, render::actions};
pub(super) use crate::app::{
    abi::Text,
    epub::{band_geometry::BandGeometry, render_resources::ActionLabels as Labels},
};
use crate::{
    app::{
        self, abi,
        epub::render_resources::physical::{Physical, Query},
        scene::list::{Replay, Use},
    },
    display_source::DisplaySource,
};
use core::ffi::c_void;
use xp_core::glyph::GlyphTarget;

type Raw = *mut c_void;

/// PresentationSource in PresentationSource.h.
#[repr(C)]
pub(super) struct Source {
    pub(super) owner: Raw,
    pub(super) replay: Replay,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Source>() == 8);

// The settings list and the sleep screen name the same C layouts with their own types.
#[allow(clashing_extern_declarations)]
extern "C" {
    fn xp_native_recorded_source() -> *const Source;
    fn xp_native_sleep_displayed() -> *const Source;
    fn xp_native_sleep_publish(owner: Raw, replay: Replay);
    fn freeink_x3_abandon_band();
}

pub(super) unsafe fn band(rows: Raw, first: i32, count: i32) -> *const u8 {
    redraw::rows_band(&mut *rows.cast(), first, count)
}
pub(super) unsafe fn release(rows: Raw) {
    redraw::rows_drop(rows.cast())
}
pub(super) unsafe fn prepare(rows: Raw, first: Option<&Text>) -> bool {
    redraw::rows_prepare(&mut *rows.cast(), first)
}
pub(super) unsafe fn release_pixels(rows: Raw) {
    redraw::rows_release_pixels(&mut *rows.cast())
}
pub(super) unsafe fn presentation() -> *const Source {
    xp_native_recorded_source()
}
pub(super) unsafe fn displayed() -> *const Source {
    xp_native_sleep_displayed()
}
pub(super) unsafe fn publish(owner: Raw, replay: Replay) {
    xp_native_sleep_publish(owner, replay)
}
pub(super) unsafe fn forget(owner: Raw) {
    #[cfg(target_os = "none")]
    crate::app::epub::render::xp_native_reader_source(owner, 0);
    #[cfg(not(target_os = "none"))]
    let _ = owner;
}
pub(super) unsafe fn publish_geometry(popup: Raw) {
    #[cfg(target_os = "none")]
    option_popup::selection::publish(popup);
    #[cfg(not(target_os = "none"))]
    let _ = popup;
}
pub(super) unsafe fn refresh() {
    (app::app().unwrap().resources.refresh)(xp_ui::scene::Refresh::Fast as u8)
}
pub(super) unsafe fn inverted() -> bool {
    app::app().unwrap().epub.query(Query::Inverted) != 0
}
pub(super) unsafe fn source(source: *mut DisplaySource) -> bool {
    app::app().unwrap().epub.source(source)
}
pub(super) unsafe fn abandon() {
    freeink_x3_abandon_band()
}
pub(super) unsafe fn allocate(bytes: usize) -> *mut u8 {
    (app::app().unwrap().resources.buffer_allocate)(abi::MEMORY_DEFAULT, bytes)
}
pub(super) unsafe fn free(data: *mut u8) {
    (app::app().unwrap().resources.buffer_release)(abi::MEMORY_DEFAULT, data)
}
pub(super) unsafe fn target() -> GlyphTarget {
    let mut page = core::mem::MaybeUninit::uninit();
    crate::page_render::direct::xp_native_render_target(page.as_mut_ptr());
    page.assume_init().glyphs
}

/// Put the live dialog over the page. The rows are consumed in every case.
pub(super) unsafe fn wrap(rows: Loan, popup: Raw, selection: i32, repeat: bool) -> Option<Loan> {
    #[cfg(all(target_os = "none", feature = "band-only"))]
    return option_popup::page::wrap(rows, popup, selection, repeat);
    // Only the C3 band profiles show a dialog over a page.
    #[cfg(not(all(target_os = "none", feature = "band-only")))]
    {
        let _ = (rows, popup, selection, repeat);
        None
    }
}

/// Lend the page through the owner of the reader action messages.
#[allow(clippy::too_many_arguments)]
pub(super) unsafe fn actions(
    root: (Raw, Replay),
    page: Replay,
    labels: &Labels,
    remember: unsafe fn(Raw, &Labels) -> bool,
    visit: Use,
    context: Raw,
    out: Raw,
    repeat: bool,
) -> bool {
    #[cfg(target_os = "none")]
    return actions::replay(
        &actions::Source {
            owner: root.0,
            root: root.1,
            page,
            labels: *labels,
            remember,
        },
        visit,
        context,
        out,
        repeat,
    );
    // The host has no action owner, so its lookup never has a message.
    #[cfg(not(target_os = "none"))]
    {
        let _ = (root.1, labels, remember);
        page(root.0, visit, context, out, repeat)
    }
}
