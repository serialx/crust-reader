use super::*;
use crate::app::{epub, home_books};
use crate::library::card::{self, DirectoryFile, Place};
use core::cell::Cell;
use core::ffi::CStr;
use xp_core::book::cache_key;

// Initial probe, scanning directory and current entry are the only
// overlapping handles. Native objects never move while open.
#[derive(Default)]
pub(in crate::app) struct Card {
    slots: [UnsafeCell<Place>; 3],
    busy: Cell<u8>,
}

pub(in crate::app) struct Handle<'a> {
    // Fields drop in order. Return the bit only after the HAL destructor.
    file: DirectoryFile<'a>,
    reservation: Reservation<'a>,
}

struct Reservation<'a> {
    card: &'a Card,
    bit: u8,
}

impl Card {
    fn acquire(&self, path: &CStr, parent: Option<&DirectoryFile>) -> Option<Handle<'_>> {
        let index = self.busy.get().trailing_ones() as usize;
        let cell = self.slots.get(index)?;
        // SAFETY: This unused cell is exclusive until reservation drops. The
        // synchronous constructor does not reenter this local pool.
        let file = unsafe { &mut *cell.get() }.open(parent, path)?;
        let bit = 1 << index;
        self.busy.set(self.busy.get() | bit);
        Some(Handle {
            file,
            reservation: Reservation { card: self, bit },
        })
    }
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        self.card.busy.set(self.card.busy.get() & !self.bit);
    }
}

impl File for Handle<'_> {
    fn directory(&self) -> bool {
        self.file.directory()
    }
    fn rewind(&mut self) {
        self.file.rewind()
    }
    fn position(&self) -> usize {
        self.file.position()
    }
    fn next(&mut self) -> Option<Self> {
        self.reservation.card.acquire(c"", Some(&self.file))
    }
    fn read_error(&self) -> bool {
        // SAFETY: The handle owns this live HAL file for the call.
        unsafe { (XP_FILES_PHYSICAL.error)(self.file.raw()) }
    }
    fn seek(&mut self, cursor: usize) -> bool {
        self.file.seek(cursor)
    }
    fn name(&self, out: &mut Scratch) -> usize {
        self.file.name(out)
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
        // SAFETY: Except for root, paths borrow Text with its trailing NUL.
        self.acquire(unsafe { CStr::from_ptr(terminated(path).cast()) }, None)
    }
    fn show_hidden(&self) -> bool {
        card::show_hidden()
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
        crate::library::cache::sleep_image_changed(path)
    }
}
