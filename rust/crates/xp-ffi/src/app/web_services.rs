//! Loop-task resources shared with the web session.
use super::*;
pub(crate) use crate::library::cache::clear as clear_cache;
pub(crate) fn sleep_image_changed(path: &core::ffi::CStr) {
    crate::library::cache::sleep_image_changed(path.to_bytes());
}
use core::ffi::c_char;
pub(crate) fn tr(id: u16) -> *const c_char {
    app().map_or(c"".as_ptr(), |a| unsafe {
        xp_core::i18n::get((a.resources.language)(), id)
    })
}
pub(crate) fn cache(path: &[u8]) -> Option<resources::Text> {
    files::device::cache_path(path)
}
unsafe extern "C" {
    fn xp_web_sample_back(input: *mut xp_ui::model::Input, home: u8) -> bool;
}
/// The Home gesture of the last poll, also of a poll inside a pass.
pub(super) unsafe fn home_gesture() -> bool {
    xp_web_sample_back(&mut xp_ui::model::Input::default(), home_action())
}
pub(crate) unsafe fn sample_back(input: *mut xp_ui::model::Input) -> bool {
    let Some(a) = app() else { return false };
    a.poll_deferred();
    if a.runtime.contact() {
        (a.runtime.delay_ms)(6);
        a.poll_deferred();
    }
    xp_web_sample_back(input, home_action())
}
pub(crate) fn delete_web_clippings(path: &[u8]) -> bool {
    clippings_facade::storage(|store| store.delete_for_path(path, b"epub")).unwrap_or(false)
}

pub(crate) fn mark_web_library_dirty() {
    if app().is_some() {
        crate::library::builder::mark_dirty();
    }
}
pub(crate) unsafe fn web_http() -> &'static crate::http_transfer::Leaves {
    &*(epub::manual_sync::XP_READER_SYNC.http)()
}
