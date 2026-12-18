// Compile the browser's actual Client contract without pulling the rest of
// the App and its firmware imports into the single-thread allocation driver.
use crate::{
    field,
    opds::{
        client::{Client, Tokens, Transport},
        json::Publication,
        Error, Feed,
    },
};
use xp_ui::catalog::{hits::Hits, state::*};
#[path = "../../rust/crates/xp-ffi/src/app/catalog/client.rs"]
pub mod adapter;
#[path = "../../rust/crates/xp-ffi/src/app/catalog/browser.rs"]
pub mod browser;

#[derive(Default)]
pub struct Text(Vec<u8>);
impl Text {
    fn copy(s: &[u8]) -> Result<Self, Error> {
        let mut out = Vec::new();
        if !s.is_empty() {
            out.try_reserve_exact(s.len() + 1)?;
            out.extend_from_slice(s);
            out.push(0);
        }
        Ok(Self(out))
    }
    pub fn bytes(&self) -> &[u8] {
        self.0.strip_suffix(&[0]).unwrap_or_default()
    }
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    fn clear(&mut self) {
        self.0.clear()
    }
}

mod row_presenter {
    pub struct Model<S> {
        pub state: S,
    }
    impl<S> Model<S> {
        pub fn changed(&mut self) {}
    }
    pub trait Lock<S, H, R> {
        fn with<T>(&mut self, f: impl FnOnce(&mut Model<S>) -> T) -> T;
    }
}
enum Details<T> {
    Publication(T),
}
pub enum Return<T> {
    Stay,
    Book(T),
}
impl<T> Details<T> {
    fn returned(self, _: bool, _: usize, _: impl FnOnce()) -> Return<T> {
        unreachable!()
    }
}
pub struct Store;
impl adapter::Visit for Store {
    type Book = ();
    fn save(&mut self, t: &Tokens) -> bool {
        unsafe { crate::tokenWrite() }
        field(&t.access);
        field(&t.refresh);
        field(&t.endpoint);
        true
    }
    fn install(&mut self, feed: &Feed, _: bool) -> usize {
        feed.entries.len()
    }
    fn retain(&self, _: &Feed, _: usize) -> Option<()> {
        None
    }
    fn self_href(_: &()) -> &[u8] {
        b""
    }
    fn details(_: &mut (), _: &[u8], _: Option<&[u8]>, _: Option<Publication>) {
        unreachable!()
    }
    fn release_fonts(&mut self) {}
    fn cover<T: Transport>(&mut self, _: &(), _: &Client<T>) -> Option<Text> {
        None
    }
    fn remove(&mut self, _: &[u8]) {
        unreachable!()
    }
}
