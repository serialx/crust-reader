//! Home borrows one index file. Only rows that survive the recent-book and
//! existence checks need their metadata blobs read.
extern crate alloc;

use super::{abi, resources::Text};
use crate::library::builder::{self, Stats};
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    ptr::{self, NonNull},
};
use xp_core::library::{
    format::{self, Header},
    reader::Read,
};

pub(super) fn read_header(
    services: &abi::Resources,
    file: *mut c_void,
    header: &mut Header,
    rejection: &mut u8,
) -> bool {
    let size = unsafe { (services.library_count)(file, ptr::from_mut(header).cast()) };
    if size == 0 {
        return false;
    }
    *rejection = format::validate(header, size, false);
    *rejection == 0
}

pub(super) struct Library {
    file: NonNull<c_void>,
    services: &'static abi::Resources,
    output: Vec<u8>,
    pub failed: bool,
    pub oom: bool,
    rejection: u8,
}
impl Library {
    pub fn open(services: &'static abi::Resources) -> Option<Self> {
        Some(Self {
            file: NonNull::new(unsafe { (services.library_open)() })?,
            services,
            output: Vec::new(),
            failed: false,
            oom: false,
            rejection: 0,
        })
    }
    pub fn header(&mut self) -> Option<Header> {
        let mut header = Header::default();
        read_header(
            self.services,
            self.file.as_ptr(),
            &mut header,
            &mut self.rejection,
        )
        .then_some(header)
    }
    pub fn empty(&self) -> bool {
        self.output.is_empty()
    }
    pub fn text(&self) -> Option<Text> {
        Text::copy(&self.output).ok()
    }
    fn read_at(&mut self, at: u32, bytes: *mut u8, len: usize) -> bool {
        let ok = unsafe { (self.services.library_row)(self.file.as_ptr(), at, bytes, len) } != 0;
        self.failed |= !ok;
        ok
    }
}
impl Drop for Library {
    fn drop(&mut self) {
        unsafe { (self.services.library_close)(self.file.as_ptr(), self.rejection) };
    }
}
impl Read for Library {
    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        self.read_at(at, out.as_mut_ptr(), out.len())
    }
    fn string(&mut self, at: u32, len: usize, append: bool) -> Option<u8> {
        if !append {
            self.output.clear();
        }
        if self.oom || self.output.try_reserve_exact(len).is_err() {
            self.oom = true;
            return None;
        }
        let start = self.output.len();
        self.output.resize(start + len, 0);
        let dst = self.output[start..].as_mut_ptr();
        if len != 0 && !self.read_at(at, dst, len) {
            return None;
        }
        Some(self.output.last().copied().unwrap_or(0))
    }
    fn append(&mut self, bytes: &[u8]) {
        if self.output.try_reserve_exact(bytes.len()).is_err() {
            self.oom = true;
        } else {
            self.output.extend_from_slice(bytes);
        }
    }
    fn fail(&mut self) {
        self.failed = true;
    }
}

#[inline(never)]
pub(super) fn rebuild(_services: &abi::Resources, metadata: bool) -> bool {
    builder::rebuild(b"/\0", &mut Stats::default(), metadata)
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub extern "C" fn xp_test_home_library_build(
    _setup: abi::LibraryRebuild,
    metadata: u8,
    stats: &mut Stats,
) -> u8 {
    u8::from(builder::rebuild(b"/\0", stats, metadata != 0))
}

#[inline(never)]
pub(crate) fn metadata(path: &[u8], xtc: bool) -> Result<Option<builder::BookMetadata>, ()> {
    let app = super::app().ok_or(())?;
    if xtc {
        return super::home_books::Xtc::open(app.resources, path)
            .map(|book| book.metadata(path).ok_or(()))
            .transpose();
    }
    let path = Text::copy(path).map_err(|_| ())?;
    Ok(super::epub::book_owner::library_metadata(
        &path,
        app.resources,
        app.epub,
        app.runtime.now_ms,
    )
    .map(|(title, author)| builder::BookMetadata::owned(title, author)))
}
