//! Synchronous page sink and the owned paragraph used by chapter assembly.
use super::*;
use crate::{
    chapter::services::{Span, Trace},
    para::{
        paragraph::{self, Metrics},
        paragraph_extract, Allocator,
    },
};
use alloc::alloc::{alloc, dealloc};
use core::{
    alloc::Layout as Allocation,
    ffi::c_void,
    ptr::{self, NonNull},
};

#[derive(Clone, Copy)]
pub struct ParagraphContext {
    allocator: *const Allocator,
    metrics: *const Metrics,
    context: *mut c_void,
    language: i32,
}

pub use super::storage::Storage;

pub struct Payload {
    pub(super) storage: *mut Storage,
    pub(super) index: usize,
}
impl Drop for Payload {
    fn drop(&mut self) {
        // The chapter owns storage after assembly and drops every payload first.
        unsafe {
            (*self.storage).release(self.index);
        }
    }
}

#[repr(C)]
pub struct FontOperation {
    pub operation: u32,
    pub font: i32,
    pub argument: u32,
}
#[repr(u32)]
pub enum FontOperationKind {
    Variant,
    Ready,
}
impl FontOperation {
    pub fn kind(&self) -> Option<FontOperationKind> {
        match self.operation {
            0 => Some(FontOperationKind::Variant),
            1 => Some(FontOperationKind::Ready),
            _ => None,
        }
    }
}
pub type FontFallback = unsafe extern "C" fn(*mut c_void, *const FontOperation) -> i32;
pub type FontReceiver =
    unsafe extern "C" fn(*mut c_void, *const FontOperation, FontFallback) -> i32;

/// Input and output spans are synchronous borrows. No callback may reenter assembly.
#[repr(C)]
pub struct Callbacks {
    pub allocator: unsafe extern "C" fn() -> *const Allocator,
    pub metrics: *const Metrics,
    pub language: unsafe extern "C" fn() -> i32,
    pub reclaim_paragraph_memory: unsafe extern "C" fn(),
    pub entity_lookup: unsafe extern "C" fn(*mut c_void, Span) -> Span,
    pub entity_buffer: unsafe extern "C" fn(*mut c_void, u32) -> Span,
    #[cfg(any(not(feature = "sd-font-catalog"), feature = "chapter-test", test))]
    pub font_variant: unsafe extern "C" fn(*mut c_void, i32, f32) -> i32,
    #[cfg(all(feature = "sd-font-catalog", not(any(feature = "chapter-test", test))))]
    pub font_operation: FontReceiver,
    pub line_height: unsafe extern "C" fn(*mut c_void, i32, f32) -> i32,
    pub codepoint:
        Option<unsafe extern "C" fn(*mut c_void, i32, u32, u8, *mut i32, *mut i32) -> u8>,
    #[cfg(any(not(feature = "sd-font-catalog"), feature = "chapter-test", test))]
    pub font_ready: unsafe extern "C" fn(*mut c_void, i32, i32) -> i32,
    #[cfg(all(feature = "sd-font-catalog", not(any(feature = "chapter-test", test))))]
    pub font_fallback: FontFallback,
    pub complete: unsafe extern "C" fn(*mut c_void, u32, Span, Position) -> u8,
    #[cfg(feature = "chapter-test")]
    pub probe_image:
        unsafe extern "C" fn(*mut c_void, Span, *mut i32, *mut bool, *mut u16, *mut u16) -> u8,
    #[cfg(feature = "chapter-test")]
    pub image_paths: unsafe extern "C" fn(*mut c_void, *mut Span, *mut Span),
    pub pending_anchor: unsafe extern "C" fn(*mut c_void) -> Span,
    pub defer_anchor: unsafe extern "C" fn(*mut c_void, Span),
    pub toc_anchor: unsafe extern "C" fn(*mut c_void, u32) -> Span,
    pub anchor_count: unsafe extern "C" fn(*mut c_void) -> u32,
    pub record_anchor: unsafe extern "C" fn(*mut c_void, u16),
    pub table_file: unsafe extern "C" fn(
        *mut c_void,
        *mut crate::chapter::State,
        crate::chapter::table::UseReader,
    ),
    pub trace: unsafe extern "C" fn(*mut c_void, *const Trace),
    pub trace_bytes: unsafe extern "C" fn(*mut c_void, Span),
    pub diagnostic:
        Option<unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32, *const u8, u32)>,
}

#[derive(Clone, Copy)]
pub struct PageSink {
    pub(in crate::chapter) backend: crate::chapter::backend::Backend,
    pub(in crate::chapter) storage: *mut Storage,
    pub(in crate::chapter) link_index: Option<usize>,
    pub(in crate::chapter) engine: *const crate::textm::native::Engine,
}
impl PageSink {
    pub(in crate::chapter) fn anchor_is_toc(&self, pending: &[u8]) -> bool {
        let mut index = 0;
        loop {
            let Some(text) = self.backend.toc_anchor(index) else {
                return false;
            };
            if pending == text {
                return true;
            }
            index += 1;
        }
    }

    pub(in crate::chapter) fn native_engine(&self) -> Option<&crate::textm::native::Engine> {
        // The stable chapter owner outlives every synchronous sink operation.
        unsafe { self.engine.as_ref() }
    }
    fn payload(&self, index: usize) -> Payload {
        Payload {
            storage: self.storage,
            index,
        }
    }
    fn quiet_ascender(&self, font: i32) -> i32 {
        if let Some(e) = self.native_engine() {
            crate::textm::font_ascender(&e.face(font))
        } else {
            {
                let (metrics, context) = self.backend.metrics();
                unsafe { (metrics.ascender.unwrap())(context, font) }
            }
        }
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn extra_ascent(&self, font: i32, fonts: Option<[i32; 3]>, base: i32) -> i32 {
        let Some(fonts) = fonts else {
            return 0;
        };
        let resolve = |f| self.backend.font_ready(f, base);
        let mut ascent = self.quiet_ascender(resolve(font));
        for f in fonts {
            if f != 0 {
                ascent = ascent.max(self.quiet_ascender(resolve(f)));
            }
        }
        ascent - self.quiet_ascender(resolve(font))
    }
    #[cfg_attr(target_os = "none", link_section = ".text.xp_line")]
    fn placed_metrics(&mut self, line: &Payload, options: Options, row: bool) -> LineMetrics {
        let (font, fonts, words, ruby, x) = unsafe { (*self.storage).font_data(line) };
        let font = if font == 0 { options.font } else { font };
        let ruby_height = |s: &mut Self| {
            let ascent = s.ascender(font);
            if ruby {
                ascent / 2
            } else {
                0
            }
        };
        let spaced_height = |s: &mut Self| s.line_height(font, options.compression);
        let (spaced, ruby_shift) = if row {
            (spaced_height(self), ruby_height(self))
        } else {
            let ruby = ruby_height(self);
            (spaced_height(self), ruby)
        };
        let extra = self.extra_ascent(font, fonts, options.font);
        LineMetrics {
            x,
            words,
            base_height: spaced + extra,
            glyph_height: self.raw_line_height(font) + extra + ruby_shift,
            ruby_shift,
        }
    }
}
impl Sink for PageSink {
    type Payload = Payload;
    type Image = ();
    fn diagnostic(&self, event: Diagnostic, a: u32, b: u32, c: u32, text: &[u8]) {
        self.backend.diagnostic(event, a, b, c, text);
    }

    fn paragraph_context(&self) -> Option<ParagraphContext> {
        let allocator = self.backend.allocator();
        let (metrics, context) = self.backend.metrics();
        Some(ParagraphContext {
            allocator,
            metrics,
            context,
            language: self.backend.language(),
        })
    }

    fn create_line(&mut self, line: &paragraph_extract::Output) -> Result<Payload> {
        let result = unsafe { (*self.storage).line(line, self.backend.reclaim()) };
        if result.is_err() {
            unsafe { (&*self.backend.allocator()).diagnose(crate::para::Diagnostic::LineArena, 0) };
        }
        let index = result?;
        Ok(self.payload(index))
    }
    #[cfg(feature = "chapter-trace")]
    fn trace(&self, observation: super::trace::Observation<'_>) {
        use core::fmt::{self, Write};
        struct Writer(PageSink);
        impl Write for Writer {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                self.0.backend.trace_bytes(text.as_bytes());
                Ok(())
            }
        }
        let _ = write!(Writer(*self), "{observation}");
    }
    fn reclaim_paragraph_memory(&mut self) {
        self.backend.reclaim().call();
    }
    fn pending_anchor(&self) -> &[u8] {
        self.backend.pending_anchor()
    }
    fn defer_anchor(&mut self, text: &[u8]) -> Result {
        self.backend.defer_anchor(Span::new(text))
    }

    fn anchor_starts_chapter(&self) -> bool {
        self.anchor_is_toc(self.pending_anchor())
    }
    fn record_anchor(&mut self, page: u16) -> Result {
        self.backend.record_anchor(page)
    }
    #[cfg(feature = "publisher-fonts")]
    fn family_variant(&mut self, font: i32, scale: f32, family: u32) -> i32 {
        if family != 0 {
            if let crate::chapter::backend::Backend::Reader { services } = self.backend {
                let id = unsafe { services.as_ref().publisher_font(family, scale) };
                if id != 0 {
                    return id;
                }
            }
        }
        self.font_variant(font, scale)
    }
    fn font_variant(&mut self, font: i32, scale: f32) -> i32 {
        let value = self.backend.font_variant(font, scale);
        observe!(self, "resolveFontVariant", font, scale, value);
        if value == 0 {
            font
        } else {
            value
        }
    }
    fn line_height(&mut self, font: i32, compression: f32) -> i32 {
        let value = if let Some(e) = self.native_engine() {
            crate::textm::compressed_line_height(&e.face(font), compression)
        } else {
            self.backend.line_height(font, compression)
        };
        observe!(self, "getLineHeight", font, compression, value);
        value
    }
    fn raw_line_height(&mut self, font: i32) -> i32 {
        let value = if let Some(e) = self.native_engine() {
            crate::textm::line_height(&e.face(font))
        } else {
            self.backend.line_height(font, 0.0)
        };
        observe!(self, "getLineHeight", font, value);
        value
    }
    fn ascender(&mut self, font: i32) -> i32 {
        let (metrics, context) = self.backend.metrics();
        let value = if let Some(e) = self.native_engine() {
            crate::textm::font_ascender(&e.face(font))
        } else {
            unsafe { (metrics.ascender.unwrap())(context, font) }
        };
        observe!(self, "getFontAscenderSize", font, value);
        value
    }
    fn space_width(&mut self, font: i32) -> i32 {
        let (metrics, context) = self.backend.metrics();
        let value = if let Some(e) = self.native_engine() {
            crate::textm::space_width(&mut e.face(font), 0)
        } else {
            unsafe { (metrics.space.unwrap())(context, font, 0) }
        };
        observe!(self, "getSpaceWidth", font, 0u8, value);
        value
    }
    fn codepoint(&mut self, font: i32, cp: u32, style: u8) -> Option<(i32, i32)> {
        if let Some(e) = self.native_engine() {
            return crate::textm::codepoint_metrics(&mut e.face(font), cp, style);
        }
        self.backend.codepoint(font, cp, style)
    }

    fn line_metrics(&mut self, line: &Payload, options: Options) -> LineMetrics {
        self.placed_metrics(line, options, false)
    }
    fn line_glyph_height(&mut self, line: &Payload, options: Options) -> i32 {
        let (font, fonts, _, ruby, _) = unsafe { (*self.storage).font_data(line) };
        let font = if font == 0 { options.font } else { font };
        let raw = self.raw_line_height(font);
        let extra = self.extra_ascent(font, fonts, options.font);
        let ascent = self.ascender(font);
        raw + extra + if ruby { ascent / 2 } else { 0 }
    }
    fn row_line_metrics(&mut self, line: &Payload, options: Options) -> LineMetrics {
        self.placed_metrics(line, options, true)
    }
    fn set_line_margin(&mut self, line: &mut Payload, left: i16) {
        unsafe {
            (*self.storage).set_margin(line, left);
        }
    }
    fn line_links<'a>(&'a mut self, line: &'a mut Payload) -> &'a [LineLink] {
        self.link_index = Some(line.index);
        unsafe { (*self.storage).links(line) }
    }
    fn release_line_links(&mut self) {
        if let Some(index) = self.link_index.take() {
            unsafe {
                (*self.storage).release_links(index);
            }
        }
    }
    fn complete(&mut self, page: Page<Payload>, position: Position) -> Result {
        let bytes = unsafe { (*self.storage).encode(&page, self.backend.reclaim())? };
        let length = bytes.len();
        let result = self.backend.complete(bytes, position);
        unsafe {
            (*self.storage).retire_page(length);
        }
        result
    }
    fn probe_image(
        &mut self,
        src: &[u8],
        counter: &mut i32,
        popup: &mut bool,
    ) -> Result<ImageProbe<()>> {
        self.backend.probe_image(src, counter, popup)
    }

    fn create_image(&mut self, _: (), width: i32, height: i32) -> Result<Payload> {
        let (path, source) = self.backend.image_paths();
        let index = unsafe {
            (*self.storage).image(
                path,
                source,
                width as i16,
                height as i16,
                self.backend.reclaim(),
            )?
        };
        Ok(self.payload(index))
    }
}

pub struct OwnedParagraph(NonNull<paragraph::Paragraph>);
impl OwnedParagraph {
    pub fn pointer(&self) -> *mut paragraph::Paragraph {
        self.0.as_ptr()
    }
    fn get(&self) -> &paragraph::Paragraph {
        unsafe { self.0.as_ref() }
    }
    fn get_mut(&mut self) -> &mut paragraph::Paragraph {
        unsafe { self.0.as_mut() }
    }
}
impl Drop for OwnedParagraph {
    fn drop(&mut self) {
        unsafe {
            ptr::drop_in_place(self.pointer());
            dealloc(
                self.pointer().cast(),
                Allocation::new::<paragraph::Paragraph>(),
            );
        }
    }
}
impl<B> Paragraph<B> for OwnedParagraph {
    fn create<S: Sink<Payload = B>>(style: Block, options: Options, sink: &mut S) -> Result<Self> {
        let context = sink.paragraph_context().ok_or(Error::Allocation)?;
        let pointer =
            NonNull::new(unsafe { alloc(Allocation::new::<paragraph::Paragraph>()).cast() })
                .ok_or(Error::Allocation)?;
        unsafe {
            paragraph::Paragraph::initialize(
                pointer.as_ptr(),
                context.allocator,
                style,
                options.hyphenation && style.keep_with_next == 0,
                options.focus,
                options.indent_spaces,
                native_starts_rtl,
            );
        }
        Ok(Self(pointer))
    }
    fn style(&self) -> Block {
        self.get().block
    }
    fn set_style(&mut self, style: Block) {
        self.get_mut().block = style;
    }
    fn size(&self) -> u32 {
        self.get().tokens.len() as u32
    }
    fn dropped(&self) -> bool {
        self.get().dropped
    }
    fn reset_indent(&mut self) {
        self.get_mut().first_consumed = false;
        self.get_mut().paragraph_emitted = false;
    }
    fn suppress_indent(&mut self) {
        self.get_mut().first_consumed = true;
    }
    fn prepare_font<S: Sink<Payload = B>>(&mut self, sink: &mut S, font: i32, scale: f32) -> i32 {
        let p = self.get_mut();
        let mut variant = |_slot: usize, scale: f32| {
            #[cfg(feature = "publisher-fonts")]
            {
                sink.family_variant(font, scale, p.families[_slot])
            }
            #[cfg(not(feature = "publisher-fonts"))]
            {
                sink.font_variant(font, scale)
            }
        };
        let layout_font = variant(0, scale);
        for slot in 1..usize::from(p.slots) {
            p.fonts[slot] = variant(slot, p.scales[slot]);
        }
        p.block.font_id = if layout_font == font { 0 } else { layout_font };
        layout_font
    }
    fn layout<S: Sink<Payload = B>>(
        &mut self,
        sink: &mut S,
        layout: Layout,
        mut emit: impl FnMut(&mut S, Line<B>) -> Result,
    ) -> Result {
        let context = sink.paragraph_context().ok_or(Error::Allocation)?;
        struct Emission<'a, S, F> {
            sink: &'a mut S,
            emit: &'a mut F,
            paragraph: *const paragraph::Paragraph,
            result: Result,
            stop: *mut u8,
        }
        unsafe extern "C" fn receive<
            B,
            S: Sink<Payload = B>,
            F: FnMut(&mut S, Line<B>) -> Result,
        >(
            raw: *mut c_void,
            line: *const paragraph_extract::Output,
        ) -> u8 {
            let emission = &mut *raw.cast::<Emission<'_, S, F>>();
            let line = &*line;
            emission.result = emission.sink.create_line(line).and_then(|payload| {
                (emission.emit)(
                    emission.sink,
                    Line {
                        payload,
                        visible_offset: line.visible_offset,
                        lines_after: (*emission.paragraph).lines_after as u32,
                    },
                )
            });
            if emission.result.is_err() {
                *emission.stop = 1;
            }
            u8::from(emission.result != Err(Error::Allocation))
        }
        fn receiver<B, S: Sink<Payload = B>, F: FnMut(&mut S, Line<B>) -> Result>(
            _: &F,
        ) -> unsafe extern "C" fn(*mut c_void, *const paragraph_extract::Output) -> u8 {
            receive::<B, S, F>
        }
        let receive = receiver::<B, S, _>(&emit);
        let mut stopped = 0u8;
        let mut emission = Emission {
            sink,
            emit: &mut emit,
            paragraph: self.pointer(),
            result: Ok(()),
            stop: &mut stopped,
        };
        unsafe {
            extract(
                self.pointer(),
                layout,
                context,
                &stopped,
                (&mut emission as *mut Emission<'_, S, _>).cast(),
                receive,
            );
        }
        emission.result
    }
}

// Keep the metrics/options frame shared across ordinary, drop-cap and table layout.
#[inline(never)]
unsafe fn extract(
    paragraph: *mut paragraph::Paragraph,
    layout: Layout,
    context: ParagraphContext,
    stop: *const u8,
    receiver: *mut c_void,
    receive: unsafe extern "C" fn(*mut c_void, *const paragraph_extract::Output) -> u8,
) {
    let options = paragraph_extract::Options {
        font: layout.font,
        width: layout.width,
        include_last: u8::from(layout.last),
        tracking: layout.character_spacing,
        spacing: layout.word_spacing,
        max_lines: layout.max_lines,
        language: context.language,
        stop,
        context: receiver,
        emit: receive,
    };
    let prototype = &*context.metrics;
    let metrics = Metrics {
        context: context.context,
        trace: prototype.trace,
        advance: prototype.advance,
        space: prototype.space,
        kerning: prototype.kerning,
        space_advance: prototype.space_advance,
        ascender: prototype.ascender,
        is_sd: prototype.is_sd,
        prepare: prototype.prepare,
        starts_rtl: prototype.starts_rtl,
        visual_order: prototype.visual_order,
        native: prototype.native,
        engine: ptr::null(),
    };
    paragraph_extract::layout(paragraph, &metrics, &options);
}

unsafe extern "C" fn native_starts_rtl(text: paragraph::Span, depth: i32) -> u8 {
    let bytes = if text.len == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(text.data, text.len as usize)
    };
    u8::from(crate::bidi::starts_with_rtl(bytes, depth))
}
