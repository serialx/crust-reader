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
/// The plugin catalog owner (XP_APP_PLUGINS).
#[cfg(not(feature = "app-test"))]
pub(super) use plugins::create as plugin_catalog;
#[cfg(test)]
mod scene;
#[cfg(test)]
mod tests;

#[cfg(test)]
type Model<R> = row_presenter::Model<State, Hits, R>;

// The child carries no native result pointer. OPDS retains the publication
// while plugins retain their list. Only OPDS owns a temporary cover.
#[cfg(any(test, not(feature = "app-test")))]
#[derive(Debug, PartialEq)]
enum Details<T> {
    Publication(T),
    Plugin(usize),
}
#[cfg(any(test, not(feature = "app-test")))]
#[derive(Debug, PartialEq)]
enum Return<T> {
    Reload,
    Acquire(T),
    Download(usize),
    Stay,
}
#[cfg(any(test, not(feature = "app-test")))]
impl<T> Details<T> {
    fn returned(self, cancelled: bool, count: usize, cleanup: impl FnOnce()) -> Return<T> {
        match self {
            Self::Publication(book) => {
                cleanup();
                if cancelled {
                    Return::Reload
                } else {
                    Return::Acquire(book)
                }
            }
            Self::Plugin(i) if !cancelled && i < count => Return::Download(i),
            Self::Plugin(_) => Return::Stay,
        }
    }
}
