//! Manual or sleep sync owns a cache-only book after the original reader has exited.
use super::{
    abi::XpEpubLeaves, app_abi::Runtime, progress_mapping, Native, Owner, Position, ReaderBook,
};
use crate::app::{
    app,
    epub::{book_owner::log, section_owner::FramebufferLoan},
    RenderGuard,
};
use core::{ffi::c_void, ptr::NonNull};
use xp_core::sync::mapping::{self, Rich, Span};
use xp_ui::koreader::{self, Options, Services};

#[repr(C)]
pub(in crate::app) struct Record {
    pub(in crate::app) path: Span,
    pub(in crate::app) rich_path: Span,
    pub(in crate::app) percentage: f32,
    pub(in crate::app) rich: Rich,
    pub(in crate::app) has_rich: u8,
}
#[repr(C)]
pub(in crate::app) struct Records {
    pub(in crate::app) book: *mut c_void,
    pub(in crate::app) local: Position,
    pub(in crate::app) primary: Record,
    pub(in crate::app) alternate: Record,
}
#[repr(C)]
pub(in crate::app) struct Metadata {
    pub(in crate::app) isbn: Span,
    pub(in crate::app) asin: Span,
    pub(in crate::app) series: Span,
    pub(in crate::app) index: f32,
    pub(in crate::app) has_index: u8,
}
#[repr(C)]
pub struct Upload {
    pub(in crate::app) path: Span,
    pub(in crate::app) spine: i32,
    pub(in crate::app) page: i32,
    pub(in crate::app) pages: i32,
    pub(in crate::app) paragraph: u16,
    pub(in crate::app) has_paragraph: u8,
    pub(in crate::app) write:
        unsafe extern "C" fn(*mut c_void, *const Rich, *const Span) -> *mut c_void,
    pub(in crate::app) extended: unsafe extern "C" fn(*mut c_void, *const Metadata),
    pub(in crate::app) sidecar: unsafe extern "C" fn(*mut c_void),
}

#[path = "progress_sleep.rs"]
mod sleep;

fn rich_position(
    percentage: f32,
    spine: i32,
    page: i32,
    pages: i32,
    paragraph: u16,
    has_paragraph: u8,
) -> Rich {
    Rich {
        pct: (percentage.clamp(0.0, 1.0) * 1_000_000.0 + 0.5) as u32,
        spine: spine as u16,
        page: page as u16,
        pages: pages.max(1) as u16,
        paragraph,
        has_paragraph,
    }
}

impl ReaderBook {
    fn write_extended(&self, mut write: impl FnMut(*const Metadata)) {
        let copied = self.sync_metadata(|isbn, asin, series, index| {
            let fields = Metadata {
                isbn: Span::new(isbn),
                asin: Span::new(asin),
                series: Span::new(series),
                index: index.unwrap_or_default(),
                has_index: index.is_some().into(),
            };
            write(&fields);
        });
        if copied.is_err() {
            write(core::ptr::null());
        }
    }
}

impl Upload {
    // The caller keeps the source path alive until write has copied the filename.
    #[inline(never)]
    unsafe fn build(&self, context: *mut c_void, options: &Options) {
        let rich = (options.rich != 0).then(|| {
            rich_position(
                options.local_percentage,
                self.spine,
                self.page,
                self.pages,
                self.paragraph,
                self.has_paragraph,
            )
        });
        let filename = (options.metadata != 0).then(|| {
            let path = unsafe { progress_mapping::span(self.path) };
            Span::new(xp_core::sync::document::filename(path))
        });
        let book = unsafe {
            (self.write)(
                context,
                rich.as_ref().map_or(core::ptr::null(), core::ptr::from_ref),
                filename
                    .as_ref()
                    .map_or(core::ptr::null(), core::ptr::from_ref),
            )
        };
        if filename.is_none() {
            return;
        }
        if options.extended != 0 {
            if let Some(book) = unsafe { book.cast::<ReaderBook>().as_ref() } {
                book.write_extended(|fields| unsafe { (self.extended)(context, fields) });
            }
        }
        // Parser and ZIP are both gone before reading the plugin sidecar.
        unsafe { (self.sidecar)(context) };
    }
}

/// # Safety
/// The descriptors, path, and callback context are live for this synchronous call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_koreader_upload(
    o: *const Options,
    s: *const Services,
    upload: *const Upload,
) {
    if let (Some(o), Some(s), Some(upload)) = unsafe { (o.as_ref(), s.as_ref(), upload.as_ref()) } {
        koreader::upload(s, || unsafe { upload.build(s.context, o) });
    }
}

#[repr(C)]
pub struct Progress {
    pub(in crate::app) upload: Upload,
    pub(in crate::app) read: unsafe extern "C" fn(*mut c_void, u8, *mut Records),
    pub(in crate::app) select: unsafe extern "C" fn(*mut c_void, u8, u8, *const Position),
}

impl ReaderBook {
    // A standalone book also supports forward mapping without a reader session.
    fn sync_source(&self) -> Native<'_, '_> {
        Native {
            owner: Owner::Sync(self),
            book: NonNull::from(self).cast(),
            section: None,
            section_spine: -1,
        }
    }

    // Both path spans are borrowed from the caller until selection.
    #[inline(never)]
    unsafe fn map_record(&self, local: &Position, record: &Record) -> Position {
        let xpath = unsafe { progress_mapping::span(record.path) };
        let mapped = progress_mapping::map_position(
            &mut self.sync_source(),
            xpath,
            record.percentage,
            local.spine,
            local.pages,
        );
        if mapped.has_offset != 0 || record.has_rich == 0 {
            return mapped;
        }
        // Rich mapping starts with a fresh section, even on the same spine.
        let path = unsafe { progress_mapping::span(record.rich_path) };
        progress_mapping::rich(&mut self.sync_source(), &record.rich, path, path == xpath)
            .unwrap_or(mapped)
    }
}

struct Commit {
    cache: Span,
    spine: i32,
    page: i32,
    offset: Option<u32>,
}
impl Commit {
    fn new(cache: Span, p: &Position) -> Self {
        Self {
            cache,
            spine: p.spine,
            page: p.page,
            offset: (p.has_offset != 0).then_some(p.offset),
        }
    }
    #[inline(never)]
    // The selected book owns the cache path through this synchronous write.
    fn save(self, leaves: &XpEpubLeaves) -> bool {
        let cache = unsafe { progress_mapping::span(self.cache) };
        let mut data = [0; 10];
        let size = xp_ui::reader::progress_encode(self.spine, self.page, 0, self.offset, &mut data);
        if size == 0 {
            log::message(
                leaves,
                1,
                b"ERS",
                format_args!(
                    "Progress values out of range: spine={} page={} count=0",
                    self.spine, self.page
                ),
            );
            return false;
        }
        if !super::super::persistence::save_progress(leaves, cache, &data[..size as usize]) {
            return false;
        }
        log::message(
            leaves,
            0,
            b"ERS",
            format_args!(
                "Progress saved: spine={} offset={} page={}",
                self.spine,
                self.offset.unwrap_or(0),
                self.page
            ),
        );
        true
    }
}

#[inline(never)]
unsafe fn resolve(
    progress: &Progress,
    context: *mut c_void,
    percentage: f32,
    alternate: bool,
    runtime: &'static Runtime,
    leaves: &'static XpEpubLeaves,
) -> (u32, Commit) {
    let lock = RenderGuard {
        token: unsafe { (runtime.render_lock)() },
        runtime,
    };
    let loan = FramebufferLoan::new(leaves.framebuffer_lend, leaves.framebuffer_restore);
    // A missing alternate has no strings and is never mapped.
    let mut rows: Records = unsafe { core::mem::zeroed() };
    unsafe { (progress.read)(context, u8::from(alternate), &mut rows) };
    let raw = NonNull::new(rows.book.cast::<ReaderBook>()).expect("loaded sync book");
    let book = unsafe { raw.as_ref() };
    let mut remote = unsafe { book.map_record(&rows.local, &rows.primary) };
    let mut pct = rows.primary.percentage;
    let mut selected = false;
    if alternate {
        let other = unsafe { book.map_record(&rows.local, &rows.alternate) };
        if mapping::compare(&remote, pct, &other, rows.alternate.percentage) == 2 {
            remote = other;
            pct = rows.alternate.percentage;
            selected = true;
        }
    }
    unsafe { (progress.select)(context, u8::from(alternate), u8::from(selected), &remote) };
    drop(loan);
    drop(lock);
    (
        mapping::compare(&rows.local, percentage, &remote, pct).into(),
        Commit::new(
            Span::new(unsafe { super::queries::cache_bytes(rows.book) }),
            &remote,
        ),
    )
}

/// # Safety
/// Only RUN borrows options and progress. All descriptors and callbacks
/// live through the synchronous call. After successful load,
/// read lends the cache-only book until release and strings until select.
/// Callbacks cannot reenter the run or invalidate the selected book before save.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_koreader_sync(
    event: u8,
    plugin: u8,
    o: *const Options,
    s: *const Services,
    progress: *const Progress,
) -> u8 {
    unsafe {
        koreader::abi::sync(
            event,
            plugin,
            o,
            s,
            crate::app::push_sync_wifi,
            crate::plugin::drain::after_join,
            |o, s| {
                let Some(progress) = progress.as_ref() else {
                    return;
                };
                let app = app().expect("active sync child");
                koreader::sync(
                    *o,
                    *s,
                    || progress.upload.build(s.context, o),
                    |alternate| {
                        resolve(
                            progress,
                            s.context,
                            o.local_percentage,
                            alternate,
                            app.runtime,
                            app.epub,
                        )
                    },
                    |commit| commit.save(app.epub),
                );
            },
        )
    }
}

/// # Safety
/// The activity keeps the selected cache path, position and services live for this call.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_ui_koreader_save(
    s: *const Services,
    cache: Span,
    position: *const Position,
) {
    if let (Some(s), Some(position)) = unsafe { (s.as_ref(), position.as_ref()) } {
        koreader::saved(
            s,
            Commit::new(cache, position).save(app().expect("active sync child").epub),
        );
    }
}

#[cfg(any(feature = "chapter-test", feature = "app-test"))]
#[path = "progress_sync_tests.rs"]
mod tests;
