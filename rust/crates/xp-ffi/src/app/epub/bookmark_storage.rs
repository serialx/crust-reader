use super::{EpubSession, ResourceAccess, Text};
use crate::app::bookmarks::{self, keyboard_name::KeyboardName, persistence, Record};
use crate::app::keyboard::NativeMemory;
use core::mem::MaybeUninit;

pub(super) type Name = KeyboardName<NativeMemory>;
pub(super) type Row = Record<Name>;
// Only read the previous generation when the SDK was interrupted between renames.
// A temporary file is never an input.
struct Storage<'a>(&'a EpubSession);
impl Storage<'_> {
    fn source(&self, path: &[u8]) -> Option<Text> {
        let mut name = Text::copy(path).ok()?;
        if unsafe { (self.0.resources.path_exists)(name.wire()) != 0 } {
            return Some(name);
        }
        name.assign_parts(&[path, b".bak"]).ok()?;
        (unsafe { (self.0.resources.path_exists)(name.wire()) != 0 }).then_some(name)
    }
}
impl persistence::Storage for Storage<'_> {
    fn exists(&self, path: &[u8]) -> bool {
        self.source(path).is_some()
    }
    fn mkdir(&self, path: &[u8]) {
        if let Ok(path) = Text::copy(path) {
            unsafe { (self.0.leaves.path_mkdir)(path.wire()) };
        }
    }
    fn read_file<T>(&self, path: &[u8], consume: impl FnOnce(&[u8]) -> T) -> Option<T> {
        super::persistence::read_file(self.0.leaves, &self.source(path)?, consume)
    }
    fn write_file_atomic(&self, path: &[u8], bytes: &[u8]) -> bool {
        let (Ok(path), Ok(size)) = (Text::copy(path), u32::try_from(bytes.len())) else {
            return false;
        };
        unsafe { (self.0.leaves.storage_write_file_atomic)(path.wire(), bytes.as_ptr(), size) != 0 }
    }
    #[cfg_attr(not(xp_log_level = "2"), inline(always))]
    fn log(
        &self,
        severity: u8,
        origin: &[u8],
        arguments: core::fmt::Arguments<'_>,
        tail: &[&[u8]],
    ) {
        super::book_owner::log::with_tail(self.0.leaves, severity, origin, arguments, tail);
    }
}
impl EpubSession {
    fn prepare_bookmarks(
        &self,
        access: &ResourceAccess<'_>,
    ) -> Result<persistence::Prepared, bookmarks::Error> {
        #[cfg(feature = "app-test")]
        return self.with_bookmarks(access, persistence::prepare);
        #[cfg(not(feature = "app-test"))]
        {
            use persistence::Storage as _;
            unsafe extern "C" {
                fn xp_bookmark_digest(xpath: super::app_abi::Text, out: *mut u8) -> bool;
            }
            let path = persistence::path(self.path().bytes())?;
            let io = Storage(self);
            if !io.exists(&path) {
                return self.with_bookmarks(access, persistence::prepare);
            }
            io.read_file(&path, |previous| {
                self.with_bookmarks(access, |rows| {
                    crate::app::bookmark_sync::edit(previous, rows, xp_bookmark_digest)
                })
            })
            .ok_or(bookmarks::Error::InvalidInput)?
        }
    }
    #[inline(never)]
    pub(super) fn read_bookmarks(&self, access: &ResourceAccess<'_>) {
        self.mutate_bookmarks(access, |rows| *rows = Default::default());
        if self.book(access).is_none() {
            return;
        }
        // The native child and reader both use the EPUB path, including odd filenames.
        let path = self.path().bytes();
        if let Some(rows) = persistence::read::<Name>(&Storage(self), path) {
            self.mutate_bookmarks(access, |target| *target = rows);
        }
    }
    #[inline(never)]
    pub(super) fn write_bookmarks(&self, access: &ResourceAccess<'_>) -> bool {
        let prepared = self.prepare_bookmarks(access);
        persistence::write(&Storage(self), self.path().bytes(), prepared)
    }
    #[inline(never)]
    pub(super) fn save_bookmarks(&self) -> bool {
        let prepared = {
            let access = self.lock_resources();
            self.prepare_bookmarks(&access)
        };
        persistence::write(&Storage(self), self.path().bytes(), prepared)
    }
    #[inline(never)]
    pub(super) fn export_clipping(
        &self,
        title: &[u8],
        author: &[u8],
        chapter: &[u8],
        page: i32,
        text: &[u8],
    ) -> bool {
        let Some(physical) = (unsafe { self.leaves.clipping_physical.as_ref() }) else {
            return false;
        };
        let io = crate::app::clippings_native::Native {
            leaves: self.leaves,
            resources: self.resources,
            physical,
        };
        bookmarks::export::write(
            &io,
            || {
                let mut value = MaybeUninit::uninit();
                (unsafe { (self.leaves.local_calendar)(value.as_mut_ptr()) } != 0)
                    .then(|| unsafe { value.assume_init() })
            },
            bookmarks::export::Clipping {
                title,
                author,
                chapter,
                page,
                text,
            },
        )
    }
}
