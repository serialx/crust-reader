//! Catalog visits for the App owner harness. The three launches still use
//! the native activities. Keep their physical resources out of the model.
use super::{abi, keyboard, resources::Text, row_presenter};
use xp_ui::catalog::{driver, hits::Hits, state::*};

mod browser;
mod details;
mod editor;
mod plugins;
mod scene;
mod tests;

type Model<R> = row_presenter::Model<State, Hits, R>;

// The child carries no native result pointer. OPDS retains the publication
// while plugins retain their list. Only OPDS owns a temporary cover.
#[derive(Debug, PartialEq)]
enum Details<T> {
    Publication(T),
    Plugin(usize),
}
#[derive(Debug, PartialEq)]
enum Return<T> {
    Reload,
    Acquire(T),
    Download(usize),
    Stay,
}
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
