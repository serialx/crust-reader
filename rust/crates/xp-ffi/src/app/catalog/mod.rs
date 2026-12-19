//! Server visits and the host-only browser and plugin models.
#[cfg(not(feature = "app-test"))]
pub(super) mod device;
#[cfg(not(feature = "app-test"))]
#[allow(dead_code)] // Used by the plugin catalog in the next commit.
pub(super) mod hub;
#[cfg(not(feature = "app-test"))]
pub(super) mod opds;
#[cfg(not(feature = "app-test"))]
#[allow(dead_code)] // Used by the plugin catalog in the next commit.
pub(super) mod plugin_physical;
#[cfg(not(feature = "app-test"))]
#[allow(dead_code)] // Used by the plugin catalog in the next commit.
pub(super) mod shell;
#[cfg(test)]
use super::row_presenter;
use super::{abi, keyboard, resources::Text};
use xp_ui::catalog::{driver, hits::Hits, state::*};

#[cfg(test)]
mod browser;
#[cfg(test)]
mod details;
mod editor;
#[cfg(test)]
mod plugins;
#[cfg(test)]
mod scene;
#[cfg(test)]
mod tests;

#[cfg(test)]
type Model<R> = row_presenter::Model<State, Hits, R>;

// The child carries no native result pointer. OPDS retains the publication
// while plugins retain their list. Only OPDS owns a temporary cover.
#[cfg(test)]
#[derive(Debug, PartialEq)]
enum Details<T> {
    Publication(T),
    Plugin(usize),
}
#[cfg(test)]
#[derive(Debug, PartialEq)]
enum Return<T> {
    Reload,
    Acquire(T),
    Download(usize),
    Stay,
}
#[cfg(test)]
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
