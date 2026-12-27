// SAFETY(unsafe_code): app-test fixtures lend path bytes until the next synchronous setter.
use super::{abi::XpEpubLeaves, app_abi};
pub(super) unsafe fn save_state(leaves: &XpEpubLeaves) {
    unsafe { (leaves.state_save)() };
}
pub(super) unsafe fn add(leaves: &XpEpubLeaves, _: &app_abi::Resources, book: &app_abi::Book) {
    unsafe { (leaves.recents_add)(book) };
}
pub(super) unsafe fn remove(leaves: &XpEpubLeaves, path: app_abi::Text) -> bool {
    unsafe { (leaves.recents_remove)(path) != 0 }
}
pub(super) unsafe fn update_path(
    leaves: &XpEpubLeaves,
    from: app_abi::Text,
    to: app_abi::Text,
    old_cache: app_abi::Text,
    new_cache: app_abi::Text,
) {
    unsafe { (leaves.recents_update_path)(from, to, old_cache, new_cache) };
}

impl XpEpubLeaves {
    pub(in crate::app) fn open_path(&self) -> app_abi::Text {
        unsafe { (self.state_open_path)() }
    }
    pub(super) unsafe fn set_open_path(&self, text: app_abi::Text) {
        (self.state_set_open_path)(text);
    }
    pub(super) unsafe fn reset_reader_count(&self) {
        (self.state_reset_reader_count)();
    }
}
