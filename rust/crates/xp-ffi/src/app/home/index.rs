// SAFETY(unsafe_code): Home owns the native index handle from open through close.
use super::super::{abi, home_library, home_platform};
#[cfg(feature = "app-test")]
use crate::library::builder::{self, Stats};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::library::format::Header;

pub(in crate::app) struct IndexFile {
    file: NonNull<c_void>,
    services: &'static abi::Resources,
    rejection: u8,
}

impl IndexFile {
    pub(in crate::app) fn open(services: &'static abi::Resources) -> Option<Self> {
        Some(Self {
            file: home_platform::open(services)?,
            services,
            rejection: 0,
        })
    }

    pub(in crate::app) fn header(&mut self) -> Option<Header> {
        let mut header = Header::default();
        // SAFETY: open transferred this file to us. The mutable borrow excludes other reads.
        let size = unsafe { home_platform::header(self.services, self.file.as_ptr(), &mut header) };
        home_library::validate_header(&header, size, &mut self.rejection).then_some(header)
    }

    pub(in crate::app) fn row(&mut self, at: u32, out: &mut [u8]) -> bool {
        // SAFETY: the owned file and the output are exclusively borrowed for this read.
        unsafe { home_platform::row(self.services, self.file.as_ptr(), at, out) }
    }
}

impl Drop for IndexFile {
    fn drop(&mut self) {
        // SAFETY: only open constructs this owner. No file loan survives a read.
        unsafe { home_platform::close(self.services, self.file, self.rejection) };
    }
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
