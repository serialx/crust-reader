use super::{abi::XpEpubLeaves, app_abi, book_owner::log};
use crate::settings::{recent, save, Bytes, State};

impl XpEpubLeaves {
    pub(crate) fn open_path(&self) -> app_abi::Text {
        let Bytes { data, len } = State::path();
        app_abi::Text { data, len }
    }
    pub(super) unsafe fn set_open_path(&self, text: app_abi::Text) {
        State::set_path(text.bytes().unwrap_or_default());
    }
    pub(super) fn reset_reader_count(&self) {
        State::reset_count();
    }
}

pub(super) fn save_state(leaves: &XpEpubLeaves) {
    save::save_state::<true>(|| {
        log::with_tail(
            leaves,
            1,
            b"PERSIST",
            format_args!("Failed to write "),
            &[b"/.crosspoint/state.json"],
        );
    });
}

pub(super) unsafe fn add(
    _leaves: &XpEpubLeaves,
    _resources: &app_abi::Resources,
    value: &app_abi::Book,
) {
    recent::add(
        [value.path, value.title, value.author, value.cover]
            .map(|t| unsafe { t.bytes().unwrap_or_default() }),
    );
}
pub(super) unsafe fn remove(_leaves: &XpEpubLeaves, path: app_abi::Text) -> bool {
    recent::remove(unsafe { path.bytes().unwrap_or_default() })
}
pub(super) unsafe fn update_path(
    _leaves: &XpEpubLeaves,
    from: app_abi::Text,
    to: app_abi::Text,
    old_cache: app_abi::Text,
    new_cache: app_abi::Text,
) {
    unsafe {
        recent::update_path(
            from.bytes().unwrap_or_default(),
            to.bytes().unwrap_or_default(),
            old_cache.bytes().unwrap_or_default(),
            new_cache.bytes().unwrap_or_default(),
        )
    }
}
