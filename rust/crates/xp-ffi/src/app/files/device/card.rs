use super::*;
use crate::app::{epub, home_books};
pub(in crate::app) use crate::library::card::FilesPool as Card;
use crate::library::card::{self, Child, Handle};
use core::ffi::CStr;
use xp_core::book::cache_key;

impl File for Handle<'_> {
    type Entry<'dir>
        = Child<'dir>
    where
        Self: 'dir;
    fn directory(&self) -> bool {
        self.directory()
    }
    fn rewind(&mut self) {
        self.rewind()
    }
    fn position(&self) -> usize {
        self.position()
    }
    fn next(&mut self) -> Option<Self::Entry<'_>> {
        self.next()
    }
    fn read_error(&self) -> bool {
        self.read_error()
    }
    fn seek(&mut self, cursor: usize) -> bool {
        self.seek(cursor)
    }
}

impl storage::Entry for Child<'_> {
    fn directory(&self) -> bool {
        self.directory()
    }
    fn name(&self, out: &mut Scratch) -> usize {
        self.name(out)
    }
}

// Only the synchronous header painter needs a raw pointer. Its path
// borrows terminated Text storage except for the root literal.
pub(super) fn terminated(path: &[u8]) -> *const u8 {
    if path == b"/" {
        c"/".as_ptr().cast()
    } else {
        path.as_ptr()
    }
}

impl<'a> Storage for &'a Card {
    type Handle = Handle<'a>;
    fn open(&self, path: &CStr) -> Option<Self::Handle> {
        Card::open(self, path)
    }
    fn show_hidden(&self) -> bool {
        card::show_hidden()
    }
    fn less(&self, a: &CStr, b: &CStr) -> bool {
        card::less(a, b)
    }
    fn exists(&self, path: &CStr) -> bool {
        card::exists(path)
    }
    fn cache_path(&self, path: &[u8]) -> Option<Text> {
        match home_books::book_kind(path) {
            Some(abi::BOOK_REFLOWABLE) => epub::session_book::find_cache_path(
                &Text::copy(path).ok()?,
                app().epub,
                app().resources,
            ),
            Some(abi::BOOK_XTC) => {
                // SAFETY: The native hash borrows the path only for this call.
                let hash = unsafe { (app().epub.native_path_hash)(abi::Text::from_bytes(path)) };
                let mut cache = Text::default();
                cache
                    .assign_parts(&[
                        b"/.crosspoint/",
                        cache_key::key(hash, true, &mut [0; cache_key::MAX_LEN]),
                    ])
                    .ok()?;
                Some(cache)
            }
            _ => Some(Text::default()),
        }
    }
    fn remove(&self, path: &CStr) -> bool {
        card::remove(path)
    }
    fn remove_tree(&self, path: &CStr) -> bool {
        crate::library::cache::remove_tree(path)
    }
    fn rmdir(&self, path: &CStr) -> bool {
        card::rmdir(path)
    }
    fn sleep_image_changed(&self, path: &[u8]) {
        crate::library::cache::sleep_image_changed(path)
    }
}
