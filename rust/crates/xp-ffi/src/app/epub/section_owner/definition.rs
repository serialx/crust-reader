//! Synchronous, image-free Chapter for dictionary and Details fragments.
//! The slot remains private until every emitted arena has been validated.
use super::{
    super::{abi::XpEpubHeap, book_owner::log, page_owner::Page, Text},
    allocator, diagnostics, input, lifecycle, BuildRecords,
};
use crate::{
    app::{self, stable_owner, App},
    chapter::{self, Chapter},
    dictionary::html::{xp_dictionary_html, xp_dictionary_html_limit, xp_dictionary_html_ready},
};
use core::{
    cell::{Cell, UnsafeCell},
    ffi::c_void,
    mem::MaybeUninit,
    ptr::{self, NonNull},
};
use xp_core::{page, textm};
use xp_layout::{
    chapter::{
        assembly::{self, Diagnostic, Error, ImageProbe, Position},
        services::Trace,
        table::UseReader,
        ReaderServices, State,
    },
    para::{paragraph::Metrics, Allocator},
};

#[repr(C)]
pub(in crate::app::epub) struct Storage {
    open: unsafe extern "C" fn(*mut c_void, *const u8) -> bool,
    write: unsafe extern "C" fn(*mut c_void, *const u8, usize) -> usize,
    close: unsafe extern "C" fn(*mut c_void),
    language: unsafe extern "C" fn() -> i32,
    pub(in crate::app::epub) reserve: unsafe extern "C" fn(*mut c_void, usize) -> bool,
    append: unsafe extern "C" fn(*mut c_void, *const page::Info, u32) -> *mut u8,
    clear: unsafe extern "C" fn(*mut c_void),
}
extern "C" {
    pub(in crate::app::epub) static XP_HTML_STORAGE: Storage;
}

// The owner keeps all handles private until the last arena validates, and clears on failure.
pub(in crate::app::epub) unsafe fn append_page(
    pages: *mut c_void,
    bytes: &[u8],
    visible: u32,
) -> page::Result<usize> {
    let info = page::inspect(bytes)?;
    let raw = unsafe { (XP_HTML_STORAGE.append)(pages, &info, visible) };
    if raw.is_null() {
        return Err(page::Error::Invalid);
    }
    let arena = unsafe {
        raw.write_bytes(0, info.arena_size);
        core::slice::from_raw_parts_mut(raw, info.arena_size)
    };
    page::decode(bytes, visible, arena).and_then(|_| Page::validate_arena(arena))?;
    Ok(usize::from(info.elements))
}

const PATH: &core::ffi::CStr = c"/.crosspoint/dicthtml.tmp";

fn heap(app: &App) -> (usize, usize) {
    let mut out = MaybeUninit::<XpEpubHeap>::uninit();
    let heap = unsafe {
        (app.epub.heap_snapshot)(out.as_mut_ptr());
        out.assume_init()
    };
    (heap.free_bytes as usize, heap.largest_block as usize)
}

// Open uses the dictionary's write-only flags. Close even on short write,
// before reopening for parsing. Only a completed write enters the remove path.
unsafe fn normalize(data: *const u8, len: usize) -> bool {
    let mut file = MaybeUninit::<[usize; 4]>::uninit();
    let raw = file.as_mut_ptr().cast();
    let ops = &XP_HTML_STORAGE;
    let ok = (ops.open)(raw, PATH.as_ptr().cast()) && xp_dictionary_html(data, len, raw, ops.write);
    (ops.close)(raw);
    ok
}

/// # Safety
/// The fragment is readable for len bytes, disjoint from the exclusive native
/// HtmlPages owner. The app and renderer remain live through synchronous layout.
#[no_mangle]
#[inline(never)]
pub unsafe extern "C" fn xp_dictionary_html_pages(
    data: *const u8,
    len: usize,
    width: u16,
    height: u16,
    pages: *mut c_void,
) -> i32 {
    let Some(app) = app::app() else { return 0 };
    let (free, largest) = heap(app);
    if !xp_dictionary_html_ready(free, largest) || !normalize(data, len) {
        log::message(
            app.epub,
            1,
            b"DHTML",
            format_args!("Cannot prepare styled definition"),
        );
        return 0;
    }
    let count = build(app, width, height, pages).unwrap_or(0);
    (app.epub.path_remove)(app::abi::Text::from_terminated(PATH.to_bytes_with_nul()));
    if count == 0 {
        (XP_HTML_STORAGE.clear)(pages);
        log::message(
            app.epub,
            1,
            b"DHTML",
            format_args!("Definition parse/layout failed"),
        );
    }
    count
}

struct Services {
    app: &'static App,
    input: input::Input,
    path: Text,
    metrics: Metrics,
    pages: *mut c_void,
    count: Cell<usize>,
    elements: Cell<usize>,
    stopped: Cell<bool>,
    pending: UnsafeCell<Text>,
    records: UnsafeCell<BuildRecords>,
}

#[inline(never)]
unsafe fn build(app: &'static App, width: u16, height: u16, pages: *mut c_void) -> Option<i32> {
    if !(XP_HTML_STORAGE.reserve)(pages, 64) {
        return None;
    }
    let path = Text::copy(PATH.to_bytes()).ok()?;
    let fonts = app.resources.font_owner;
    let services: stable_owner::StableOwner<Services> =
        stable_owner::allocate(|out: *mut Services| {
            out.write(Services {
                app,
                path,
                pages,
                input: input::Input::new(app.resources),
                metrics: Metrics {
                    context: fonts.get().cast_mut(),
                    trace: None,
                    advance: None,
                    space: None,
                    kerning: None,
                    space_advance: None,
                    ascender: None,
                    is_sd: None,
                    prepare: crate::font_sd::xp_sd_font_prepare_spans,
                    starts_rtl: None,
                    visual_order: None,
                    native: Some(crate::font_registry::xp_font_registry_provider),
                    engine: ptr::null(),
                },
                count: Cell::new(0),
                elements: Cell::new(0),
                stopped: Cell::new(false),
                pending: UnsafeCell::new(Text::default()),
                records: UnsafeCell::new(BuildRecords::new(app.resources)),
            });
        })?
        .into();
    let mut spec = MaybeUninit::uninit();
    app.epub
        .settings_render_spec(fonts, width, height, spec.as_mut_ptr());
    let mut spec = spec.assume_init();
    spec.embedded_style = 0;
    spec.images = 2;
    let chapter =
        Chapter::create_reader(services.pointer(), ptr::null(), &lifecycle::options(&spec)).ok()?;
    let ok = services.parse(chapter);
    // Abort drops Chapter before the input file and buffer. Successful finish
    // already closed both. Neither path can outlive the service allocation.
    Chapter::destroy(chapter);
    (ok && !services.stopped.get()).then(|| services.count.get() as i32)
}

impl Services {
    #[inline(never)]
    unsafe fn parse(&self, handle: NonNull<Chapter>) -> bool {
        if !Chapter::begin(handle)
            || self.input.replace_buffer(1024).is_none()
            || !self.input.open(self.app.epub, &self.path)
        {
            return false;
        }
        let start = (self.app.runtime.now_ms)();
        loop {
            let count = self.input.read();
            let done = self.input.available() == 0;
            if count > 1024 || (count == 0 && !done) {
                return false;
            }
            let status =
                chapter::feed_diagnostic(handle.as_ptr(), self.input.bytes(), count, done.into());
            if status as u32 >> 8 != 0 {
                diagnostics::parse_error(self.app.epub, status);
            }
            if self.stopped.get() || Chapter::oom(handle) {
                return false;
            }
            match status as u8 {
                0 => continue,
                1 => break,
                _ => return false,
            }
        }
        log::message(
            self.app.epub,
            0,
            b"EHP",
            format_args!(
                "Time to parse and build pages: {} ms",
                (self.app.runtime.now_ms)().wrapping_sub(start)
            ),
        );
        self.input.release_buffer();
        self.input.close();
        Chapter::finish(handle)
    }
}

// Chapter only receives shared access. Its input, output and anchor loans are
// disjoint, and table pre-scan owns a second file for the duration of the visit.
unsafe impl ReaderServices for Services {
    fn metrics(&self) -> &Metrics {
        &self.metrics
    }
    fn allocator(&self) -> &Allocator {
        unsafe { allocator::table(self.app.epub) }
    }
    fn language(&self) -> i32 {
        unsafe { (XP_HTML_STORAGE.language)() }
    }
    fn entity_lookup(&self, spelling: &[u8]) -> Option<&[u8]> {
        crate::book_policy::entity(spelling).map(core::ffi::CStr::to_bytes)
    }
    fn entity_buffer(&self, minimum: u32) -> Option<NonNull<[u8]>> {
        self.input.replace_buffer(minimum)
    }
    fn font_variant(&self, font: i32, scale: f32) -> i32 {
        let owner = self.app.resources.font_owner;
        unsafe {
            #[cfg(feature = "sd-font-catalog")]
            if let Some(id) = crate::font_sd::catalog::variant(owner.get().cast(), font, scale) {
                return id;
            }
            self.app.epub.font_variant(owner, font, scale)
        }
    }
    fn line_height(&self, font: i32, compression: f32) -> i32 {
        if compression == 0.0 {
            return unsafe { self.app.resources.line_height(font) };
        }
        let provider = unsafe {
            crate::font_registry::xp_font_registry_provider(self.app.resources.font_owner.get())
        };
        let engine = unsafe { textm::native::Engine::new(provider) };
        textm::compressed_line_height(&engine.face(font), compression)
    }
    fn codepoint(&self, font: i32, codepoint: u32, style: u8) -> Option<(i32, i32)> {
        unsafe {
            self.app
                .epub
                .font_codepoint(self.app.resources.font_owner, font, codepoint, style)
        }
    }
    fn font_ready(&self, font: i32, fallback: i32) -> i32 {
        let owner = self.app.resources.font_owner;
        unsafe {
            #[cfg(feature = "sd-font-catalog")]
            if let Some(id) = crate::font_sd::catalog::ready(owner.get().cast(), font, fallback) {
                return id;
            }
            self.app.epub.font_ready(owner, font, fallback)
        }
    }
    fn complete(&self, bytes: &[u8], position: Position) -> assembly::Result {
        let added = unsafe { append_page(self.pages, bytes, position.visible) }
            .map_err(|_| Error::Allocation)?;
        let (free, largest) = heap(self.app);
        if xp_dictionary_html_limit(self.count.get(), self.elements.get(), added, free, largest)
            != 0
        {
            self.stopped.set(true);
            unsafe { (XP_HTML_STORAGE.clear)(self.pages) };
            return Err(Error::Stopped);
        }
        self.count.set(self.count.get() + 1);
        self.elements.set(self.elements.get() + added);
        Ok(())
    }
    fn probe_image(&self, _: &[u8], _: &mut i32, _: &mut bool) -> assembly::Result<ImageProbe<()>> {
        Ok(ImageProbe::Unsupported)
    }
    fn image_paths(&self) -> (&[u8], &[u8]) {
        (&[], &[])
    }
    fn pending_anchor(&self) -> &[u8] {
        unsafe { &*self.pending.get() }.bytes()
    }
    fn defer_anchor(&self, text: &[u8]) -> assembly::Result {
        unsafe { (&mut *self.pending.get()).assign(text) }.map_err(|_| Error::Allocation)
    }
    fn toc_anchor(&self, _: u32) -> Option<&[u8]> {
        None
    }
    fn anchor_count(&self) -> u32 {
        unsafe { &*self.records.get() }.anchors.len() as u32
    }
    fn record_anchor(&self, page: u16) -> assembly::Result {
        unsafe { (&mut *self.records.get()).push_anchor(&mut *self.pending.get(), page) }
            .map_err(|_| Error::Allocation)
    }
    unsafe fn table_file(&self, state: *mut State, visitor: UseReader) {
        input::table(self.app.epub, &self.path, state, visitor);
    }
    fn trace(&self, _: &Trace) {}
    fn trace_bytes(&self, _: &[u8]) {}
    fn diagnostic(&self, event: Diagnostic, a: u32, b: u32, c: u32, text: &[u8]) {
        diagnostics::chapter(self.app.epub, event, a, b, c, text);
    }
}
