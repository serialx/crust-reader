//! Cache-only book for manual and sleep sync. The reader session has
//! already released its book before the first network request.
use super::{app_abi, cache, queries, ReaderBook, Text, XpEpubLeaves};
#[cfg(not(crust_shipping))]
mod legacy {
    use super::*;
    use crate::app::epub::abi::{XpEpubBookBorrow, XpEpubBookView};
    use core::{ffi::c_void, ptr::NonNull};

    unsafe extern "C" fn cumulative(raw: *mut c_void, index: i32) -> u32 {
        // SAFETY: The host queries its original handle before close.
        unsafe { queries::cumulative_size(raw, index) }.unwrap_or(0)
    }

    static QUERIES: XpEpubBookBorrow = XpEpubBookBorrow {
        spine: queries::spine,
        toc: queries::toc,
        cumulative,
        spine_for_size: queries::spine_for_size,
        stream: queries::stream,
        item_size: queries::item_size,
    };

    #[repr(C)]
    pub struct SyncBookView {
        view: XpEpubBookView,
        queries: &'static XpEpubBookBorrow,
        pub(in crate::app::epub) title: app_abi::Text,
        pub(in crate::app::epub) author: app_abi::Text,
    }

    unsafe fn open(
        path: app_abi::Text,
        cache: app_abi::Text,
        out: *mut SyncBookView,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
    ) -> Option<NonNull<c_void>> {
        let out = NonNull::new(out)?;
        // SAFETY: The caller lends the path until this copy completes.
        let mut path = Text::copy(unsafe { path.bytes() }?).ok()?;
        // SAFETY: The caller lends the cache path until this copy completes.
        let cache = Text::copy(unsafe { cache.bytes() }?).ok()?;
        let book = ReaderBook::load_sync(&mut path, cache, resources, leaves, now)?;
        let raw = ReaderBook::into_raw(book);
        // SAFETY: This pointer came from into_raw above and has not escaped.
        let book = unsafe { raw.cast::<ReaderBook>().as_ref() };
        // SAFETY: The host provides a disjoint output slot and keeps the book alive.
        unsafe {
            out.as_ptr().write(SyncBookView {
                view: XpEpubBookView {
                    cache_path: book.cache_path.wire(),
                    language: app_abi::Text::from_bytes(&book.metadata.language),
                    spine_count: i32::from(book.cache.spine_count),
                    toc_count: i32::from(book.cache.toc_count),
                },
                queries: &QUERIES,
                title: app_abi::Text::from_bytes(&book.metadata.title),
                author: app_abi::Text::from_bytes(&book.metadata.author),
            });
        }
        Some(raw)
    }

    /// # Safety
    /// Input bytes live through this call. The caller supplies a writable, disjoint
    /// output and serializes queries until it returns the single owner to close.
    #[no_mangle]
    pub unsafe extern "C" fn xp_sync_book_open(
        path: app_abi::Text,
        cache: app_abi::Text,
        out: *mut SyncBookView,
    ) -> Option<NonNull<c_void>> {
        let app = crate::app::app()?;
        // SAFETY: The caller lends the paths and output, and the app owns the leaves.
        unsafe {
            open(
                path,
                cache,
                out,
                app.resources,
                app.epub,
                app.runtime.now_ms,
            )
        }
    }

    /// # Safety
    /// Only the original owner may close, once, after all queries and renders finish.
    #[no_mangle]
    pub unsafe extern "C" fn xp_sync_book_close(raw: NonNull<c_void>) {
        // SAFETY: The host returns its sole owner after all view loans end.
        unsafe { ReaderBook::close(raw) };
    }

    #[cfg(any(feature = "chapter-test", feature = "app-test"))]
    #[no_mangle]
    pub unsafe extern "C" fn xp_sync_book_test_open(
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        path: app_abi::Text,
        cache: app_abi::Text,
        out: *mut SyncBookView,
    ) -> Option<NonNull<c_void>> {
        extern "C" fn now() -> u32 {
            panic!("sync must never index a book")
        }
        // SAFETY: The test supplies a writable output and live paths and leaves.
        let owner = unsafe { open(path, cache, out, resources, leaves, now) }?;
        // After the cache-only open, TXT streaming samples the clock for diagnostics.
        extern "C" fn stream_time() -> u32 {
            0
        }
        // SAFETY: The test has not yet received the book or started a query.
        unsafe { (*owner.cast::<ReaderBook>().as_ptr()).now = stream_time };
        Some(owner)
    }
}

impl ReaderBook {
    #[inline(never)]
    pub(in crate::app::epub) fn load_sync(
        path: &mut Text,
        cache: Text,
        resources: &'static app_abi::Resources,
        leaves: &'static XpEpubLeaves,
        now: unsafe extern "C" fn() -> u32,
    ) -> Option<super::Box<Self>> {
        Self::load_for(
            path,
            cache,
            resources,
            leaves,
            now,
            false,
            true,
            cache::Consumer::Native,
        )
        .ok()
    }

    // The native sleep snapshot used xp_book_metadata_cumulative, which
    // reports the start of the window if the SD read fails.
    pub(in crate::app::epub) fn sleep_progress(&self, spine: i32, fraction: f32) -> f32 {
        use crate::book_limits::METADATA_WINDOW;
        let size = self.cache.total_size;
        if size == 0 {
            return 0.0;
        }
        let cumulative = |index| {
            self.cache
                .cumulative(index)
                .unwrap_or_else(|| self.cache.starts[(index as u32 / METADATA_WINDOW) as usize])
                as usize
        };
        let previous = if spine >= 1 { cumulative(spine - 1) } else { 0 };
        xp_core::book::progress(size as usize, previous, cumulative(spine), fraction)
    }

    pub(in crate::app::epub) fn sync_title_author(&self) -> (&[u8], &[u8]) {
        (&self.metadata.title, &self.metadata.author)
    }

    pub(in crate::app::epub) fn sync_metadata(
        &self,
        copy: impl FnOnce(&[u8], &[u8], &[u8], Option<f32>),
    ) -> Result<(), ()> {
        super::package::document::sync_metadata(&queries::items(self), copy)
    }

    pub(in crate::app::epub) fn sync_resources(
        &self,
    ) -> (&'static app_abi::Resources, &'static XpEpubLeaves) {
        (self.resources, self.cache.file.leaves)
    }
}
