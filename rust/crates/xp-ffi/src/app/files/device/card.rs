use super::*;
use crate::app::{epub, home_books};
use core::cell::Cell;
use xp_core::book::cache_key;

// Initial probe, scanning directory and current entry are the only
// overlapping handles. Native objects never move while open.
#[derive(Default)]
pub(in crate::app) struct Card {
    slots: [UnsafeCell<[usize; 4]>; 3],
    busy: Cell<u8>,
}

pub(in crate::app) struct Handle<'a> {
    card: &'a Card,
    bit: u8,
    file: *mut c_void,
}

impl Card {
    fn acquire(&self, path: *const u8, parent: *mut c_void) -> Option<Handle<'_>> {
        let index = self.busy.get().trailing_ones() as usize;
        let file = self.slots.get(index)?.get().cast();
        if !unsafe { (XP_FILES_PHYSICAL.open)(file, path, parent) } {
            return None;
        }
        let bit = 1 << index;
        self.busy.set(self.busy.get() | bit);
        Some(Handle {
            card: self,
            bit,
            file,
        })
    }
}

impl Drop for Handle<'_> {
    fn drop(&mut self) {
        unsafe { (XP_FILES_PHYSICAL.close)(self.file) };
        self.card.busy.set(self.card.busy.get() & !self.bit);
    }
}

impl File for Handle<'_> {
    fn directory(&self) -> bool {
        unsafe { (XP_FILES_PHYSICAL.directory)(self.file) }
    }
    fn rewind(&mut self) {
        unsafe { (XP_FILES_PHYSICAL.rewind)(self.file) }
    }
    fn position(&self) -> usize {
        unsafe { (XP_FILES_PHYSICAL.position)(self.file) }
    }
    fn next(&mut self) -> Option<Self> {
        self.card.acquire(ptr::null(), self.file)
    }
    fn read_error(&self) -> bool {
        unsafe { (XP_FILES_PHYSICAL.error)(self.file) }
    }
    fn seek(&mut self, cursor: usize) -> bool {
        unsafe { (XP_FILES_PHYSICAL.seek)(self.file, cursor) }
    }
    fn name(&self, out: &mut Scratch) -> usize {
        unsafe { (XP_FILES_PHYSICAL.name)(self.file, out.as_mut_ptr(), out.len()) }
    }
}

// Paths come from terminated Text storage except for the root literal.
pub(super) fn terminated(path: &[u8]) -> *const u8 {
    if path == b"/" {
        c"/".as_ptr().cast()
    } else {
        path.as_ptr()
    }
}

impl<'a> Storage for &'a Card {
    type Handle = Handle<'a>;
    fn open(&self, path: &[u8]) -> Option<Self::Handle> {
        self.acquire(terminated(path), ptr::null_mut())
    }
    fn show_hidden(&self) -> bool {
        unsafe { (XP_FILES_PHYSICAL.hidden)() }
    }
    fn sort(&self, entries: &mut [storage::Name<'_>]) {
        unsafe { (XP_FILES_PHYSICAL.sort)(entries.as_mut_ptr().cast(), entries.len()) }
    }
    fn exists(&self, path: &[u8]) -> bool {
        unsafe { (app().resources.path_exists)(abi::Text::from_bytes(path)) != 0 }
    }
    fn cache_path(&self, path: &[u8]) -> Option<Text> {
        match home_books::book_kind(path) {
            Some(abi::BOOK_REFLOWABLE) => epub::session_book::find_cache_path(
                &Text::copy(path).ok()?,
                app().epub,
                app().resources,
            ),
            Some(abi::BOOK_XTC) => {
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
    fn remove(&self, path: &[u8]) -> bool {
        unsafe { (app().epub.path_remove)(abi::Text::from_bytes(path)) != 0 }
    }
    fn remove_tree(&self, path: &[u8]) -> bool {
        unsafe { (app().epub.path_remove_tree)(abi::Text::from_bytes(path)) != 0 }
    }
    fn rmdir(&self, path: &[u8]) -> bool {
        unsafe { (XP_FILES_PHYSICAL.rmdir)(terminated(path)) }
    }
    fn sleep_image_changed(&self, path: &[u8]) {
        unsafe { (XP_FILES_PHYSICAL.changed)(terminated(path)) }
    }
}
