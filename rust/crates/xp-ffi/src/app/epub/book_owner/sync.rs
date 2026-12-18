//! Cache-only book for the native KOReader child. The reader session has
//! already released its book before the first network request.
use super::{app_abi, cache, queries, ReaderBook, Text, XpEpubLeaves};
use crate::app::epub::abi::{XpEpubBookBorrow, XpEpubBookView};
use core::{ffi::c_void, ptr::NonNull};

unsafe extern "C" fn cumulative(raw: *mut c_void, index: i32) -> u32 {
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
    title: app_abi::Text,
    author: app_abi::Text,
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
    let mut path = Text::copy(unsafe { path.bytes() }?).ok()?;
    let cache = Text::copy(unsafe { cache.bytes() }?).ok()?;
    let book = ReaderBook::load_for(
        &mut path,
        cache,
        resources,
        leaves,
        now,
        false,
        true,
        cache::Consumer::Native,
    )
    .ok()?;
    let raw = ReaderBook::into_raw(book);
    let book = unsafe { raw.cast::<ReaderBook>().as_ref() };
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
    unsafe extern "C" fn now() -> u32 {
        panic!("sync must never index a book")
    }
    let owner = unsafe { open(path, cache, out, resources, leaves, now) }?;
    // After the cache-only open, TXT streaming samples the clock for diagnostics.
    unsafe extern "C" fn stream_time() -> u32 {
        0
    }
    unsafe { (*owner.cast::<ReaderBook>().as_ptr()).now = stream_time };
    Some(owner)
}

impl ReaderBook {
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
