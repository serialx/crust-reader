//! Deterministic application leaves for the wire oracle. This fixture
//! replaces the surrounding activity and the SD card's book index only.
use crate::library::card::Name;
use crate::{
    app::{abi, resources::Text},
    http_transfer::Leaves,
};
use core::ffi::{c_char, CStr};
pub(crate) fn sleep_image_changed(path: &CStr) {
    xp_web_sleep_image_changed(path.into())
}
pub(crate) fn clear_cache(path: &CStr, cache: &CStr, deleted: bool) {
    xp_web_clear_cache(path.into(), cache.into(), deleted)
}
unsafe extern "C" {
    safe fn xp_web_sleep_image_changed(path: Name);
    safe fn xp_web_clear_cache(path: Name, cache: Name, deleted: bool);
    fn xp_test_label(id: u16) -> *const c_char;
    fn xp_test_cancel() -> bool;
    fn xp_test_web_http() -> *const Leaves;
    fn xp_test_clip(path: *const u8, len: usize) -> bool;
    fn xp_test_dirty();
}
pub(crate) fn tr(id: u16) -> *const c_char {
    if id == xp_core::i18n::ids::STR_MEMORY_ERROR {
        return xp_core::i18n::get(0, id);
    }
    unsafe { xp_test_label(id) }
}
pub(crate) fn cache(_: &[u8]) -> Option<Text> {
    Some(Text::default())
}
pub(crate) unsafe fn sample_back(_: *mut xp_ui::model::Input) -> bool {
    xp_test_cancel()
}
pub(crate) fn delete_web_clippings(path: &[u8]) -> bool {
    unsafe { xp_test_clip(path.as_ptr(), path.len()) }
}
pub(crate) fn mark_web_library_dirty() {
    unsafe { xp_test_dirty() }
}
pub(crate) unsafe fn web_http() -> &'static Leaves {
    &*xp_test_web_http()
}
pub(crate) fn load(out: &mut [u8; 32]) -> bool {
    out.fill(7);
    true
}
pub(crate) fn write(_: abi::Text, _: &[u8], _: i64) -> i32 {
    panic!("unexpected book-key operation")
}
