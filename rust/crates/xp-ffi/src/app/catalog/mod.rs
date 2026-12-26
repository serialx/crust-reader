#![deny(unsafe_code)]
//! Server visits and the host-only browser and plugin models.
#[cfg(not(feature = "app-test"))]
pub(super) mod device;
#[cfg(not(feature = "app-test"))]
pub(super) mod hub;
#[cfg(not(feature = "app-test"))]
pub(super) mod opds;
#[cfg(not(feature = "app-test"))]
pub(super) mod plugin_physical;
#[cfg(not(feature = "app-test"))]
pub(super) mod shell;
#[cfg(test)]
use super::row_presenter;
use super::{abi, keyboard, resources::Text};
use xp_ui::catalog::{driver, hits::Hits, state::*};

#[cfg(test)]
mod browser;
#[cfg(any(test, not(feature = "app-test")))]
mod details;
mod editor;
#[cfg(any(test, not(feature = "app-test")))]
mod plugins;
/// An empty error buffer selects the static memory translation. A failed
/// copy must never leave the previous error visible or try another allocation.
fn error_text(error: &mut Text, id: u16, message: &[u8], detail: &[u8]) {
    if id == xp_core::i18n::ids::STR_MEMORY_ERROR
        || if detail.is_empty() {
            error.assign(message).is_err()
        } else {
            error.assign_parts(&[message, b" (", detail, b")"]).is_err()
        }
    {
        error.clear();
    }
}

/// The plugin catalog owner (XP_APP_PLUGINS).
#[cfg(not(feature = "app-test"))]
pub(super) use plugins::create as plugin_catalog;
#[cfg(test)]
mod scene;
#[cfg(test)]
mod tests;

#[cfg(test)]
type Model<R> = row_presenter::Model<State, Hits, R>;

// The OPDS details of the host model. It retains the publication, and only it owns a
// temporary cover.
#[cfg(test)]
#[derive(Debug, PartialEq)]
enum Return<T> {
    Reload,
    Acquire(T),
    Stay,
}
