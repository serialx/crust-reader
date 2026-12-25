//! Loop-task resources shared with the web session.
use super::*;
use core::ffi::c_char;
pub(crate) fn tr(id: u16) -> *const c_char {
    app().map_or(c"".as_ptr(), |a| unsafe {
        xp_core::i18n::get((a.resources.language)(), id)
    })
}
pub(crate) fn cache(path: &[u8]) -> Option<resources::Text> {
    files::device::cache_path(path)
}
pub(crate) unsafe fn sample_back(input: *mut xp_ui::model::Input) -> bool {
    unsafe extern "C" {
        fn xp_web_sample_back(input: *mut xp_ui::model::Input, home: u8) -> bool;
    }
    let Some(a) = app() else { return false };
    a.poll_input(true);
    if a.runtime.contacts().any() {
        (a.runtime.delay_ms)(6);
        a.poll_input(true);
    }
    xp_web_sample_back(input, home_action())
}
pub(crate) fn delete_web_clippings(path: &[u8]) -> bool {
    clippings_facade::storage(|store| store.delete_for_path(path, b"epub")).unwrap_or(false)
}

pub(crate) fn mark_web_library_dirty() {
    if let Some(app) = app() {
        home_library::mark_dirty(app.resources.library_rebuild);
    }
}
pub(crate) unsafe fn web_http() -> &'static crate::http_transfer::Leaves {
    &*(epub::manual_sync::XP_READER_SYNC.http)()
}
