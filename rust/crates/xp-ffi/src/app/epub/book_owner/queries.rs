extern crate alloc;

use super::super::page_owner::LoadError;
use super::{cache, items::Items, log, ReaderBook};
use crate::app::abi as app_abi;
#[cfg(not(crust_shipping))]
use crate::app::epub::abi;
use core::ffi::c_void;
use xp_core::book::{self, residual, residual_abi::*};

/// # Safety
/// The raw pointer must refer to the real book for the full shared borrow.
/// Session fixtures use a different handle and must resolve it first.
pub(in crate::app::epub) unsafe fn owner<'a>(raw: *mut c_void) -> &'a ReaderBook {
    // SAFETY: The owner contract keeps this real book live for the borrow.
    unsafe { &*raw.cast::<ReaderBook>() }
}

pub(crate) unsafe fn spine_count(raw: *mut c_void) -> i32 {
    // SAFETY: The caller lends its open book for this count.
    unsafe { owner(raw) }.spine_count()
}
pub(crate) unsafe fn toc_count(raw: *mut c_void) -> i32 {
    i32::from(unsafe { owner(raw) }.cache.toc_count)
}
pub(crate) unsafe fn size(raw: *mut c_void) -> u32 {
    // SAFETY: The open book owns the cache for the duration of this query.
    unsafe { owner(raw) }.book_size()
}
pub(crate) unsafe fn cumulative_size(raw: *mut c_void, index: i32) -> Option<u32> {
    // SAFETY: The caller retains the cache owner through the size lookup.
    unsafe { owner(raw) }.cumulative_size(index)
}
pub(crate) unsafe extern "C" fn spine_for_size(raw: *mut c_void, size: u32) -> i32 {
    // SAFETY: The host view is queried before its paired close.
    unsafe { owner(raw) }.spine_for_size(size)
}
pub(crate) unsafe fn progress(raw: *mut c_void, index: i32, fraction: f32) -> Option<f32> {
    let size = unsafe { size(raw) };
    if size == 0 {
        return Some(0.0);
    }
    let previous = if index >= 1 {
        unsafe { cumulative_size(raw, index - 1) }?
    } else {
        0
    };
    Some(book::progress(
        size as usize,
        previous as usize,
        unsafe { cumulative_size(raw, index) }? as usize,
        fraction,
    ))
}

impl ReaderBook {
    pub(in crate::app::epub) fn spine_count(&self) -> i32 {
        i32::from(self.cache.spine_count)
    }

    pub(in crate::app::epub) fn book_size(&self) -> u32 {
        if self.cache.spine_count == 0 {
            0
        } else {
            self.cache.total_size
        }
    }

    pub(in crate::app::epub) fn spine_for_size(&self, size: u32) -> i32 {
        self.cache.spine_for_size(size)
    }

    pub(in crate::app::epub) fn cumulative_size(&self, index: i32) -> Option<u32> {
        self.cache.cumulative(index)
    }

    pub(in crate::app::epub) fn item_size(&self, href: &[u8]) -> Option<u32> {
        items(self).size(href)
    }

    pub(in crate::app::epub) fn spine_href(&self, index: i32) -> Option<alloc::vec::Vec<u8>> {
        Some(spine_row(self, index).ok()?.href)
    }
}

fn spine_row(book: &ReaderBook, index: i32) -> Result<cache::Spine, cache::Error> {
    let plan = residual::lookup(
        book.cache.loaded,
        index,
        i32::from(book.cache.spine_count),
        false,
    );
    match plan.diagnostic {
        XP_BOOK_LOOKUP_UNLOADED => log::message(
            book.cache.file.leaves,
            1,
            b"EBP",
            format_args!("getSpineItem called but cache not loaded"),
        ),
        XP_BOOK_LOOKUP_RANGE => log::message(
            book.cache.file.leaves,
            1,
            b"EBP",
            format_args!("getSpineItem index:{} is out of range", index),
        ),
        _ => (),
    }
    if plan.index >= 0 {
        return book.cache.spine(plan.index);
    }
    Ok(cache::Spine {
        href: alloc::vec::Vec::new(),
        cumulative: 0,
        toc_index: -1,
    })
}

fn chapter_error(error: cache::Error) -> LoadError {
    match error {
        cache::Error::OutOfMemory => LoadError::Memory,
        cache::Error::Invalid | cache::Error::Io => LoadError::Source,
    }
}

pub(in crate::app::epub) unsafe fn chapter_spine(
    raw: *mut c_void,
    index: i32,
) -> Result<(alloc::vec::Vec<u8>, i16), LoadError> {
    let row = spine_row(unsafe { owner(raw) }, index).map_err(chapter_error)?;
    Ok((row.href, row.toc_index))
}

pub(in crate::app::epub) unsafe fn chapter_toc(
    raw: *mut c_void,
    index: i32,
) -> Result<cache::Toc, LoadError> {
    unsafe { owner(raw) }
        .cache
        .toc(index)
        .map_err(chapter_error)
}

#[cfg(not(crust_shipping))]
pub(crate) unsafe extern "C" fn spine(
    raw: *mut c_void,
    index: i32,
    sink: abi::XpEpubSpineSink,
    context: *mut c_void,
) -> u8 {
    // The row owns its text and the cache guard is gone before the sink can reenter.
    let Ok(row) = spine_row(unsafe { owner(raw) }, index) else {
        return 0;
    };
    let value = abi::XpEpubSpine {
        href: app_abi::Text::from_bytes(&row.href),
        bytes: row.cumulative,
        toc_index: row.toc_index,
    };
    unsafe { sink(context, &value) }
}

pub(in crate::app::epub) fn toc_row(book: &ReaderBook, index: i32) -> Option<cache::Toc> {
    let plan = residual::lookup(
        book.cache.loaded,
        index,
        i32::from(book.cache.toc_count),
        true,
    );
    match plan.diagnostic {
        XP_BOOK_LOOKUP_UNLOADED => log::message(
            book.cache.file.leaves,
            0,
            b"EBP",
            format_args!("getTocItem called but cache not loaded"),
        ),
        XP_BOOK_LOOKUP_RANGE => log::message(
            book.cache.file.leaves,
            0,
            b"EBP",
            format_args!("getTocItem index:{} is out of range", index),
        ),
        _ => (),
    }
    if plan.index >= 0 {
        return book.cache.toc(plan.index).ok();
    }
    Some(cache::Toc {
        title: super::Text::default(),
        href: alloc::vec::Vec::new(),
        anchor: alloc::vec::Vec::new(),
        level: 0,
        spine_index: -1,
    })
}

#[cfg(not(crust_shipping))]
pub(crate) unsafe extern "C" fn toc(
    raw: *mut c_void,
    index: i32,
    sink: abi::XpEpubTocSink,
    context: *mut c_void,
) -> u8 {
    // SAFETY: The host owns this book until the row visitor returns.
    let book = unsafe { owner(raw) };
    let Some(row) = toc_row(book, index) else {
        return 0;
    };
    let value = abi::XpEpubToc {
        title: row.title.wire(),
        anchor: app_abi::Text::from_bytes(&row.anchor),
        spine: i32::from(row.spine_index),
        level: i32::from(row.level),
        href: app_abi::Text::from_bytes(&row.href),
    };
    unsafe { sink(context, &value) }
}
pub(crate) unsafe fn toc_for_spine(raw: *mut c_void, index: i32) -> Option<i32> {
    Some(i32::from(
        spine_row(unsafe { owner(raw) }, index).ok()?.toc_index,
    ))
}

pub(crate) unsafe fn path_text<'a>(raw: *mut c_void) -> &'a super::Text {
    unsafe { &(*raw.cast::<ReaderBook>()).path }
}

pub(crate) unsafe fn path(raw: *mut c_void, sink: app_abi::TextSink, context: *mut c_void) -> u8 {
    let book = unsafe { owner(raw) };
    unsafe { sink(context, book.path.wire()) }
}
pub(crate) unsafe fn cache_path(
    raw: *mut c_void,
    sink: app_abi::TextSink,
    context: *mut c_void,
) -> u8 {
    let book = unsafe { owner(raw) };
    unsafe { sink(context, book.cache_path.wire()) }
}
#[derive(Clone, Copy)]
pub(in crate::app::epub) enum Field {
    Title,
    Author,
    Path,
    Language,
}

impl ReaderBook {
    pub(in crate::app::epub) fn text(&self, field: Field) -> &[u8] {
        match field {
            Field::Title => &self.metadata.title,
            Field::Author => &self.metadata.author,
            Field::Path => self.path.bytes(),
            Field::Language => &self.metadata.language,
        }
    }
}

pub(crate) unsafe fn language(
    raw: *mut c_void,
    sink: app_abi::TextSink,
    context: *mut c_void,
) -> u8 {
    let book = unsafe { owner(raw) };
    unsafe { sink(context, app_abi::Text::from_bytes(&book.metadata.language)) }
}

#[cfg(crust_shipping)]
pub(in crate::app::epub) unsafe fn load_series(
    raw: *mut c_void,
    series: &mut super::super::vocabulary::Series,
) -> bool {
    let source = items(unsafe { owner(raw) });
    super::package::document::series(&source, series).is_ok()
}

pub(super) fn items(book: &ReaderBook) -> Items<'_> {
    Items {
        path: &book.path,
        protection: &book.protection,
        resources: book.resources,
        leaves: book.cache.file.leaves,
        now: book.now,
    }
}
pub(crate) unsafe extern "C" fn stream(
    raw: *mut c_void,
    href: app_abi::Text,
    chunk: u32,
    early: u8,
    sink: book::io::Sink,
    context: *mut c_void,
) -> u8 {
    let Some(href) = (unsafe { href.bytes() }) else {
        return 0;
    };
    u8::from(unsafe { items(owner(raw)).stream(href, chunk as usize, early != 0, sink, context) })
}
// ZIP and protected streams acquire their scratch before the first sink write.
pub(in crate::app::epub) unsafe fn checked_image_stream(
    raw: *mut c_void,
    href: &[u8],
    chunk: usize,
    early: bool,
    sink: book::io::Sink,
    context: *mut c_void,
) -> Result<bool, ()> {
    let book = unsafe { owner(raw) };
    let source = items(book);
    let mut scratch = super::ChapterScratch::default();
    let mut attempt = || {
        scratch.memory_failure = false;
        let ok = unsafe {
            source.stream_reserved(href, chunk, early, sink, context, Some(&mut scratch))
        };
        if scratch.memory_failure {
            Err(())
        } else {
            Ok(ok)
        }
    };
    attempt().or_else(|()| {
        unsafe { source.leaves.font_release(source.resources.font_owner) };
        attempt()
    })
}
#[cfg(feature = "display-uc8253")]
pub(in crate::app::epub) unsafe fn reserve_chapter(
    raw: *mut c_void,
    spine: i32,
    scratch: &mut super::ChapterScratch,
) -> bool {
    let book = unsafe { owner(raw) };
    if super::txt::is_text(book.path.bytes()) {
        return true;
    }
    // Only a deflated, unprotected item uses the streaming history window.
    let row = match spine_row(book, spine) {
        Ok(row) => row,
        Err(cache::Error::OutOfMemory) => return false,
        Err(_) => return true,
    };
    let mut path = alloc::vec::Vec::new();
    if xp_core::epub::normalize_href(&mut path, &row.href).is_err() {
        return false;
    }
    if book.protection.is_encrypted(&path) {
        return true;
    }
    let leaves = book.cache.file.leaves;
    let mut archive = super::zip::Archive::new(&book.path, book.resources, leaves);
    let mut shortage = false;
    match archive.lookup_checked(&path, &mut shortage) {
        Some(entry) if entry.method == 8 => {}
        _ => return !shortage,
    }
    scratch.reserved = super::inflate::InflateStorage::new(book.resources, leaves, true, true);
    scratch.reserved.is_some()
}

#[cfg(feature = "display-uc8253")]
pub(in crate::app::epub) unsafe fn stream_chapter(
    raw: *mut c_void,
    href: &[u8],
    sink: book::io::Sink,
    context: *mut c_void,
    scratch: &mut super::ChapterScratch,
) -> bool {
    unsafe { items(owner(raw)).stream_reserved(href, 8192, false, sink, context, Some(scratch)) }
}

#[cfg(not(crust_shipping))]
pub(crate) unsafe extern "C" fn item_size(
    raw: *mut c_void,
    href: app_abi::Text,
    output: *mut u32,
) -> u8 {
    let Some(href) = (unsafe { href.bytes() }) else {
        return 0;
    };
    // SAFETY: The caller keeps the archive open through the lookup.
    let Some(size) = unsafe { owner(raw) }.item_size(href) else {
        return 0;
    };
    if !output.is_null() {
        unsafe { output.write(size) };
    }
    1
}

fn find_spine(book: &ReaderBook, target: &[u8], filename: bool) -> Option<i32> {
    struct Context<'a> {
        book: &'a ReaderBook,
        row: Option<cache::Spine>,
        failed: bool,
    }
    unsafe extern "C" fn get(raw: *mut c_void, index: usize) -> residual::Span {
        let context = unsafe { &mut *raw.cast::<Context<'_>>() };
        if !context.failed {
            context.row = spine_row(context.book, index as i32).ok();
        }
        let Some(row) = context.row.as_ref() else {
            context.failed = true;
            return residual::Span::new(&[]);
        };
        residual::Span::new(&row.href)
    }
    let mut context = Context {
        book,
        row: None,
        failed: false,
    };
    let found = unsafe {
        residual::find_spine(
            target,
            usize::from(book.cache.spine_count),
            filename,
            (&mut context as *mut Context<'_>).cast(),
            get,
        )
    };
    if context.failed {
        None
    } else {
        Some(found)
    }
}
pub(crate) unsafe fn resolve_href(raw: *mut c_void, href: app_abi::Text) -> i32 {
    let Some(href) = (unsafe { href.bytes() }) else {
        return -1;
    };
    let book = unsafe { owner(raw) };
    if !book.cache.loaded {
        return -1;
    }
    let href = &href[..href.iter().position(|&b| b == b'#').unwrap_or(href.len())];
    let mut decoded = alloc::vec::Vec::new();
    if xp_core::epub::decode_href(&mut decoded, href).is_err() {
        return -1;
    }
    let mut target = alloc::vec::Vec::new();
    if xp_core::epub::normalize_href(&mut target, &decoded).is_err() {
        return -1;
    }
    find_spine(book, &target, true).unwrap_or(-1)
}
pub(crate) unsafe fn text_reference(raw: *mut c_void) -> Option<i32> {
    let book = unsafe { owner(raw) };
    let leaves = book.cache.file.leaves;
    if !book.cache.loaded {
        log::message(
            leaves,
            1,
            b"EBP",
            format_args!("getSpineIndexForTextReference called but cache not loaded"),
        );
        return Some(0);
    }
    let mut number = [0; 20];
    let digits = decimal(book.metadata.text_reference.len() as u64, &mut number);
    let cover = book
        .metadata
        .cover
        .split(|&b| b == 0)
        .next()
        .unwrap_or_default();
    let reference = book
        .metadata
        .text_reference
        .split(|&b| b == 0)
        .next()
        .unwrap_or_default();
    log::with_tail(
        leaves,
        0,
        b"EBP",
        format_args!("Core Metadata: cover({})=", book.metadata.cover.len()),
        &[cover, b", textReference(", digits, b")=", reference],
    );
    let index = find_spine(book, &book.metadata.text_reference, false)?;
    if index >= 0 {
        log::with_bytes(
            leaves,
            0,
            b"EBP",
            &[b"Text reference ", &book.metadata.text_reference],
            format_args!(" found at index {}", index),
        );
        Some(index)
    } else {
        if index == -1 {
            log::message(
                leaves,
                0,
                b"EBP",
                format_args!("Section not found for text reference"),
            );
        }
        Some(0)
    }
}

fn cache_services(book: &ReaderBook) -> book::metadata::Services {
    use book::metadata::{Diagnostic as D, Operation as O};
    unsafe extern "C" fn operation(raw: *mut c_void, operation: u32) -> u8 {
        let book = unsafe { owner(raw) };
        let path = book.cache_path.wire();
        unsafe {
            match operation {
                x if x == O::CacheExists as u32 => (book.resources.path_exists)(path),
                x if x == O::CacheRemove as u32 => (book.cache.file.leaves.path_remove_tree)(path),
                x if x == O::CacheMkdir as u32 => (book.cache.file.leaves.path_mkdir)(path),
                _ => 0,
            }
        }
    }
    unsafe extern "C" fn diagnostic(raw: *mut c_void, event: u32) {
        let leaves = unsafe { owner(raw) }.cache.file.leaves;
        match event {
            x if x == D::CacheAbsent as u32 => log::message(
                leaves,
                0,
                b"EPB",
                format_args!("Cache does not exist, no action needed"),
            ),
            x if x == D::CacheClearFailed as u32 => {
                log::message(leaves, 1, b"EPB", format_args!("Failed to clear cache"))
            }
            x if x == D::CacheCleared as u32 => log::message(
                leaves,
                0,
                b"EPB",
                format_args!("Cache cleared successfully"),
            ),
            _ => (),
        }
    }
    book::metadata::Services {
        ctx: (book as *const ReaderBook).cast_mut().cast(),
        operation,
        diagnostic: Some(diagnostic),
    }
}
pub(crate) unsafe fn setup_cache(raw: *mut c_void) {
    unsafe { book::metadata::setup_cache(&cache_services(owner(raw))) };
}
pub(crate) unsafe fn clear_cache(raw: *mut c_void) {
    unsafe { book::metadata::clear_cache(&cache_services(owner(raw))) };
}

pub(crate) fn decimal(mut value: u64, bytes: &mut [u8; 20]) -> &[u8] {
    let mut start = bytes.len();
    loop {
        start -= 1;
        bytes[start] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            return &bytes[start..];
        }
    }
}

pub(crate) unsafe fn book_view(raw: *mut c_void) -> app_abi::Book {
    let book = unsafe { owner(raw) };
    app_abi::Book {
        path: book.path.wire(),
        title: app_abi::Text::from_bytes(&book.metadata.title),
        author: app_abi::Text::from_bytes(&book.metadata.author),
        cover: app_abi::Text::from_bytes(&[]),
    }
}
pub(crate) unsafe fn cache_bytes<'a>(raw: *mut c_void) -> &'a [u8] {
    unsafe { owner(raw) }.cache_path.bytes()
}

pub(crate) unsafe fn image_stream(
    raw: *mut c_void,
    href: &[u8],
    sink: book::io::Sink,
    context: *mut c_void,
    recovery: bool,
) -> Result<bool, ()> {
    if recovery {
        return checked_image_stream(raw, href, 8192, false, sink, context);
    }
    Ok(stream(raw, app_abi::Text::from_bytes(href), 8192, 0, sink, context) != 0)
}

pub(crate) unsafe fn bind_images(raw: *mut c_void) {
    if !raw.is_null() {
        assert!(
            owner(raw).css.is_none(),
            "load releases CSS before images borrow the book"
        );
    }
    crate::page_render::images::set_extractor(
        raw,
        if raw.is_null() {
            None
        } else {
            Some(image_stream)
        },
    );
    #[cfg(feature = "app-test")]
    super::observer::observe(raw, 0);
}
