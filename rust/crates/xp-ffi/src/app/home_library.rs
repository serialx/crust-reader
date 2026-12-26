//! Home borrows one index file. Only rows that survive the recent-book and
//! existence checks need their metadata blobs read.
extern crate alloc;

use super::{abi, home_platform, resources::Text};
use crate::library::builder::{self, BuildResult, Stats};
use alloc::vec::Vec;
use core::{
    ffi::c_void,
    mem::MaybeUninit,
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
    // SAFETY: both callers hold the open index for the entire header read.
    let size = unsafe { home_platform::header(services, file, header) };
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
            file: home_platform::open(services)?,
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
}
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the Home index has a single owner and no outstanding reads.
        unsafe { home_platform::close(self.services, self.file, self.rejection) };
    }
}
impl Read for Library {
    fn read(&mut self, at: u32, out: &mut [u8]) -> bool {
        // SAFETY: this Library owns the file through Drop.
        let ok = unsafe { home_platform::row(self.services, self.file.as_ptr(), at, out) };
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
        // SAFETY: this Library owns the file through Drop.
        if len != 0
            && !unsafe {
                home_platform::row(
                    self.services,
                    self.file.as_ptr(),
                    at,
                    &mut self.output[start..],
                )
            }
        {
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
pub(super) fn rebuild(services: &abi::Resources, metadata: bool) -> bool {
    build(services.library_rebuild, metadata, &mut Stats::default())
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_test_home_library_build(
    setup: abi::LibraryRebuild,
    metadata: u8,
    stats: *mut Stats,
) -> u8 {
    u8::from(build(setup, metadata != 0, unsafe { &mut *stats }))
}

#[inline(never)]
pub(super) fn build(setup: abi::LibraryRebuild, metadata: bool, stats: &mut Stats) -> bool {
    with_services(setup, |api, dirty, ctx| {
        let result = builder::build(api, b"/\0", stats, metadata, dirty);
        if matches!(result, BuildResult::EmitFailed | BuildResult::Installed) {
            unsafe {
                setup(ctx, ptr::null_mut(), ptr::from_ref(stats).cast());
            }
        }
        if matches!(result, BuildResult::Installed) {
            builder::dirty(api, dirty, 2);
        }
        matches!(result, BuildResult::Unchanged | BuildResult::Installed)
    })
}

pub(super) fn mark_dirty(setup: abi::LibraryRebuild) {
    with_services(setup, |api, dirty, _| builder::dirty(api, dirty, 1));
}

pub(super) fn dirty(setup: abi::LibraryRebuild) -> bool {
    with_services(setup, |api, dirty, _| builder::dirty(api, dirty, 0))
}

fn with_services(
    setup: abi::LibraryRebuild,
    action: impl FnOnce(&builder::Services, &mut u8, *mut c_void) -> bool,
) -> bool {
    // LibraryBuilder.cpp checks the size and alignment of its ten file handles
    // and service table. The host HAL stores larger handles.
    const WORDS: usize = if size_of::<usize>() == 4 { 56 } else { 128 };
    let mut storage = MaybeUninit::<[usize; WORDS]>::uninit();
    let ctx = storage.as_mut_ptr().cast();
    let mut dirty = ptr::null_mut();

    // The table and dirty byte are exclusively borrowed until the closing call.
    unsafe {
        let api = setup(ctx, &mut dirty, ptr::null()).cast::<builder::Services>();
        let Some(api) = api.as_ref() else {
            return false;
        };
        let result = action(api, &mut *dirty, ctx);
        setup(ctx, ptr::null_mut(), ptr::null());
        result
    }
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
