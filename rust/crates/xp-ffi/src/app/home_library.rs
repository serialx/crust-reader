//! Home borrows one index file. Only rows that survive the recent-book and
//! existence checks need their metadata blobs read.
#![forbid(unsafe_code)]

extern crate alloc;

use super::{abi, home::index::IndexFile, resources::Text};
use crate::library::builder::{self, Stats};
use alloc::vec::Vec;
use xp_core::library::{
    format::{self, Header},
    reader::Read,
};

pub(super) fn validate_header(header: &Header, size: u64, rejection: &mut u8) -> bool {
    if size == 0 {
        return false;
    }
    *rejection = format::validate(header, size, false);
    *rejection == 0
}

pub(super) struct Library {
    file: IndexFile,
    output: Vec<u8>,
    pub failed: bool,
    pub oom: bool,
}
impl Library {
    pub fn open(services: &'static abi::Resources) -> Option<Self> {
        Some(Self {
            file: IndexFile::open(services)?,
            output: Vec::new(),
            failed: false,
            oom: false,
        })
    }
    pub fn header(&mut self) -> Option<Header> {
        self.file.header()
    }
    pub fn empty(&self) -> bool {
        self.output.is_empty()
    }
    pub fn text(&self) -> Option<Text> {
        Text::copy(&self.output).ok()
    }
}
impl Read for Library {
    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        let ok = self.file.row(at, out);
        self.failed |= !ok;
        ok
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
        let dst = &mut self.output[start..];
        if len != 0 && !self.file.row(at, dst) {
            self.failed = true;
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
