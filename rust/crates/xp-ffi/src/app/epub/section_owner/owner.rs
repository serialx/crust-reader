extern crate alloc;

use super::{
    super::{abi::XpEpubLeaves, book_owner::queries, Text},
    driver::BuildOwner,
    file::CacheFile,
};
use crate::{
    app::abi,
    section_cache::{self, LoadState, Query},
};
use alloc::{alloc::alloc, boxed::Box};
use core::{alloc::Layout, ffi::c_void, ptr::NonNull};

pub(in crate::app::epub) struct ReaderSection {
    pub(super) path: Text,
    pub(in crate::app::epub) spine: i32,
    pub(super) book: NonNull<c_void>,
    pub(super) readable: LoadState,
    pub(super) resources: &'static abi::Resources,
    pub(super) leaves: &'static XpEpubLeaves,
    pub(super) build: Option<BuildOwner>,
    pub(super) complete: bool,
    pub(in crate::app::epub) memory_failure: bool,
    pub(super) progress: Progress,
}

#[cfg(feature = "display-uc8253")]
#[repr(C)]
struct BandSection {
    section: ReaderSection,
    scratch: super::super::book_owner::ChapterScratch,
}

#[derive(Default)]
pub(super) struct Progress {
    pub consumed: u32,
    pub total: u32,
    pub smoothed: f32,
    pub smoothed_at: u32,
}

impl ReaderSection {
    #[cfg(feature = "app-test")]
    pub(super) fn storage_for_test(
        &self,
    ) -> (&Text, &'static abi::Resources, &'static XpEpubLeaves) {
        assert_eq!(self.spine, 0);
        (&self.path, self.resources, self.leaves)
    }

    // The value is copied from this frame. It must not lie under the later cache load.
    #[inline(never)]
    unsafe fn initialize(
        raw: NonNull<Self>,
        path: Text,
        spine: i32,
        book: NonNull<c_void>,
        resources: &'static abi::Resources,
        leaves: &'static XpEpubLeaves,
    ) {
        unsafe {
            raw.as_ptr().write(Self {
                path,
                spine,
                book,
                readable: LoadState::default(),
                resources,
                leaves,
                build: None,
                complete: false,
                memory_failure: false,
                progress: Progress::default(),
            });
        }
    }

    // The live ReaderBook supplies its native-hash cache root. No book borrow survives allocation.
    pub(in crate::app::epub) unsafe fn open(
        book: NonNull<c_void>,
        spine: i32,
        resources: &'static abi::Resources,
        leaves: &'static XpEpubLeaves,
    ) -> Option<NonNull<Self>> {
        let path = super::retry_allocation(
            resources,
            leaves,
            || unsafe { Self::cache_path(book, spine) },
            Option::is_none,
        )?;
        let layout = Layout::new::<Self>();
        #[cfg(feature = "display-uc8253")]
        let band = super::retain_on_shortage(leaves);
        #[cfg(feature = "display-uc8253")]
        let layout = if band {
            Layout::new::<BandSection>()
        } else {
            layout
        };
        let raw = super::retry_allocation(
            resources,
            leaves,
            || NonNull::new(unsafe { alloc(layout) }.cast::<Self>()),
            Option::is_none,
        )?;
        unsafe {
            Self::initialize(raw, path, spine, book, resources, leaves);
            #[cfg(feature = "display-uc8253")]
            if band {
                core::ptr::addr_of_mut!((*raw.cast::<BandSection>().as_ptr()).scratch)
                    .write(Default::default());
            }
        };
        Some(raw)
    }

    // The factory selects this layout using the panel, which stays fixed until reboot.
    #[cfg(feature = "display-uc8253")]
    pub(super) unsafe fn chapter_scratch(
        raw: NonNull<Self>,
    ) -> *mut super::super::book_owner::ChapterScratch {
        debug_assert!(super::retain_on_shortage(unsafe { raw.as_ref().leaves }));
        unsafe { core::ptr::addr_of_mut!((*raw.cast::<BandSection>().as_ptr()).scratch) }
    }

    pub(super) unsafe fn cache_path(book: NonNull<c_void>, spine: i32) -> Option<Text> {
        let mut path = Text::default();
        let mut digits = [0; 20];
        path.assign_parts(&[
            unsafe { queries::cache_bytes(book.as_ptr()) },
            b"/sections/",
            if spine < 0 { b"-" } else { b"" },
            queries::decimal(u64::from(spine.unsigned_abs()), &mut digits),
            b".bin",
        ])
        .ok()?;
        Some(path)
    }

    pub(in crate::app::epub) unsafe fn close(raw: NonNull<Self>) {
        unsafe { Self::suspend(raw) };
        #[cfg(feature = "display-uc8253")]
        if super::retain_on_shortage(unsafe { raw.as_ref().leaves }) {
            unsafe { drop(Box::from_raw(raw.cast::<BandSection>().as_ptr())) };
            return;
        }
        unsafe { drop(Box::from_raw(raw.as_ptr())) };
    }

    pub(in crate::app::epub) unsafe fn load(raw: NonNull<Self>, expected: &[u32; 21]) -> bool {
        let owner = raw.as_ptr();
        let mut state = unsafe { (*owner).readable };
        let result = {
            let mut io =
                unsafe { CacheFile::new(&(*owner).path, (*owner).resources, (*owner).leaves) };
            if super::retry_allocation(
                unsafe { (*owner).resources },
                unsafe { (*owner).leaves },
                || io.prepare_temporary(),
                Result::is_err,
            )
            .is_err()
            {
                unsafe { (*owner).memory_failure = true };
                return false;
            }
            section_cache::load(&mut io, expected, &mut state)
        };
        unsafe { (*owner).readable = state };
        result
    }

    pub(in crate::app::epub) unsafe fn query(raw: NonNull<Self>, query: Query) -> Option<[u32; 3]> {
        let owner = raw.as_ptr();
        let mut io = unsafe { CacheFile::new(&(*owner).path, (*owner).resources, (*owner).leaves) };
        let mut output = [0; 3];
        section_cache::query(&mut io, query, &mut output)?;
        Some(output)
    }

    pub(in crate::app::epub) unsafe fn anchor(raw: NonNull<Self>, needle: &[u8]) -> Option<u32> {
        let owner = raw.as_ptr();
        let mut io = unsafe { CacheFile::new(&(*owner).path, (*owner).resources, (*owner).leaves) };
        section_cache::anchor(&mut io, needle)
    }

    pub(in crate::app::epub) unsafe fn clear(raw: NonNull<Self>) -> bool {
        let owner = raw.as_ptr();
        let mut io = unsafe { CacheFile::new(&(*owner).path, (*owner).resources, (*owner).leaves) };
        io.prepare_temporary().is_ok() && section_cache::clear(&mut io)
    }
}
