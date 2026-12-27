//! Synchronous page draw: one font cache and one bitmap-source loan per pass.
#[path = "page_render/direct.rs"]
pub(crate) mod direct;
#[path = "page_render/images.rs"]
pub(crate) mod images;
#[cfg(feature = "reader-strips")]
#[path = "page_plan.rs"]
mod page_plan;
#[path = "page_plan/storage.rs"]
mod plan_storage;
pub(crate) use plan_storage::Plan;
#[cfg(feature = "strip-spike")]
#[path = "strip_state.rs"]
mod strip_state;
use crate::textm::{paint_glyph, GlyphPaint, Miss};
use core::{ffi::c_void, ptr, slice};
use xp_core::{
    font::raw::FontData,
    glyph::{BitmapSource, Kind, Surface},
    page::{
        self,
        render::{Canvas, Mode, Text},
    },
    textm::{
        self,
        native::{Codepoints, DrawingFace, Engine, Provider},
        FontFace, MeasureMode,
    },
};

#[cfg(feature = "display-uc8253")]
pub(crate) mod gray;

#[cfg(feature = "display-uc8253")]
pub(crate) enum Recording<'a> {
    Gray(&'a mut gray::GrayPlan),
    Preview(&'a mut crate::ui_plan::Plan),
}

#[cfg(feature = "display-uc8253")]
impl Recording<'_> {
    fn refuse(&mut self) {
        match self {
            Self::Gray(plan) => plan.reject_item(),
            Self::Preview(plan) => plan.refuse(),
        }
    }
}

trait Resources {
    fn context(&self) -> *mut c_void;
    unsafe fn ensure(&self, font: i32) -> bool;
    unsafe fn source(
        &self,
        font: i32,
        style: u8,
        source: *mut BitmapSource,
    ) -> *const *const FontData;
    unsafe fn resident(&self, font: i32, style: u8, text: *const u8, len: usize);
    unsafe fn scan(&self, font: i32, style: u8, text: *const u8);
    unsafe fn image(&self, index: u16, x: i32, y: i32, placeholder: bool);
    fn miss(&self) -> Miss;
}
type Observer = unsafe extern "C" fn(*mut c_void, *const textm::draw::Placement, i32, i32);
// Text of one style is handed to the font scan in batches of this size. The scan
// adds each codepoint alone, so the size changes only the stack frame.
const SCAN: usize = 32;
struct Renderer<'a, R: Resources> {
    engine: &'a Engine,
    provider: &'a Provider,
    services: &'a R,
    paint: *mut GlyphPaint,
    slot: *const *const FontData,
    font: i32,
    style: u8,
    scan: [u8; SCAN],
    scan_len: usize,
    scan_font: i32,
    scan_style: u8,
    observer: Option<Observer>,
    #[cfg(feature = "display-uc8253")]
    recording: Option<Recording<'a>>,
    #[cfg(feature = "display-uc8253")]
    page: page::Page<'a>,
    #[cfg(feature = "reader-strips")]
    plan: Option<&'a mut page_plan::Plan>,
    #[cfg(feature = "strip-spike")]
    strip: Option<strip_state::State<'a>>,
}
impl<R: Resources> Renderer<'_, R> {
    fn flush_scan(&mut self) {
        if self.scan_len == 0 {
            return;
        }
        self.scan[self.scan_len] = 0;
        unsafe {
            self.services
                .scan(self.scan_font, self.scan_style, self.scan.as_ptr());
        }
        self.scan_len = 0;
    }
    #[optimize(speed)]
    fn record(&mut self, font: i32, style: u8, visual: &[u8]) {
        if self.scan_font != font || self.scan_style != style {
            self.flush_scan();
        }
        self.scan_font = font;
        self.scan_style = style;
        // Flush only at codepoint boundaries; recordText observes the same order.
        let mut pos = 0;
        while let Some(cp) = xp_core::utf8::next(visual, &mut pos) {
            // ASCII needs neither shaping-token checks nor bitmap remapping.
            #[cfg(feature = "band-only")]
            let cp = if cp < 0x80 {
                cp
            } else if textm::shaping::position(cp) {
                continue;
            } else if textm::shaping::glyph(cp).is_some() {
                // Glyph IDs are already mapped by the font's shaping table.
                cp
            } else {
                let mapped = if style & textm::SMALL_CAPS != 0 {
                    xp_core::text::small_caps_upper(cp)
                } else {
                    cp
                };
                self.engine.bitmap_codepoint(font, mapped, style)
            };
            let mut bytes = [0; 4];
            let count = xp_core::utf8::encode(cp, &mut bytes);
            if self.scan_len + count >= self.scan.len() {
                self.flush_scan();
            }
            self.scan[self.scan_len..self.scan_len + count].copy_from_slice(&bytes[..count]);
            self.scan_len += count;
        }
    }
    unsafe fn select(&mut self, font: i32, style: u8) -> bool {
        let source = &(*self.paint).source;
        let stale = source.generation.is_null()
            || (*source.generation).load(core::sync::atomic::Ordering::Relaxed)
                != source.captured_generation;
        if self.slot.is_null() || self.font != font || self.style != style || stale {
            self.slot = self
                .services
                .source(font, style, ptr::addr_of_mut!((*self.paint).source));
            self.font = font;
            self.style = style;
        }
        !self.slot.is_null()
    }
    // Every step here can open a font file. Keep the glyph state out of them.
    // Return the baseline and the small capitals font of a text to paint.
    #[inline(never)]
    #[optimize(speed)]
    fn prepare_visual(
        &mut self,
        t: &Text<'_>,
        font: i32,
        visual: &[u8],
    ) -> Option<(i32, Option<i32>)> {
        let mut baseline = self.ascent(font);
        if font != t.font {
            baseline += (i32::from(self.engine.face(t.font).line_height())
                - i32::from(self.engine.face(font).line_height()))
                / 2;
        }
        let small = self.engine.companion(font, t.style, self.scanning());
        if self.scanning() {
            if let Some(small) = small {
                self.record(small, t.style, visual);
            }
            self.record(font, t.style, visual);
            return None;
        }
        unsafe {
            if font != t.font && self.engine.is_sd(font) {
                #[cfg(feature = "display-uc8253")]
                if let Some(Recording::Gray(plan)) = self.recording.as_mut() {
                    plan.reject_item();
                    return None;
                }
                self.services
                    .resident(font, t.style, visual.as_ptr(), visual.len());
            }
        }
        Some((baseline, small))
    }
    #[inline(always)]
    fn paint_visual(&mut self, t: &Text<'_>, font: i32, visual: &[u8]) {
        if let Some((baseline, small)) = self.prepare_visual(t, font, visual) {
            self.paint_glyphs(t, font, visual, baseline, small);
        }
    }
    #[inline(never)]
    #[optimize(speed)]
    fn paint_glyphs(
        &mut self,
        t: &Text<'_>,
        font: i32,
        visual: &[u8],
        baseline: i32,
        small: Option<i32>,
    ) {
        unsafe {
            let mut companion = small.and_then(|id| {
                if !self.select(id, t.style) {
                    return None;
                }
                Some(DrawingFace::new(self.slot, self.provider, id))
            });
            if !self.select(font, t.style) {
                #[cfg(feature = "display-uc8253")]
                if let Some(recording) = self.recording.as_mut() {
                    recording.refuse();
                }
                return;
            }
            (*self.paint).x = t.x;
            (*self.paint).y = t.y + baseline;
            let mut face = DrawingFace::new(self.slot, self.provider, font);
            let paint = self.paint;
            let services = self.services;
            let mut select = |alternate: bool| {
                let id = if alternate {
                    small.unwrap_or(font)
                } else {
                    font
                };
                services.source(id, t.style, ptr::addr_of_mut!((*paint).source));
            };
            // The final glyph can leave the bitmap source on the companion.
            if companion.is_some() {
                self.slot = ptr::null();
            }
            #[cfg(feature = "display-uc8253")]
            if let Some(Recording::Gray(plan)) = self.recording.as_mut() {
                #[cfg(feature = "band-only")]
                {
                    face.use_resident_fallback(self.engine);
                    if let Some(small) = companion.as_mut() {
                        small.use_resident_fallback(self.engine);
                    }
                }
                textm::draw::walk_pair(
                    &mut face,
                    companion.as_mut(),
                    Codepoints(visual),
                    t.style,
                    t.tracking,
                    false,
                    &mut select,
                    &mut |placement, other| {
                        plan.add(
                            &*self.paint,
                            if other { small.unwrap_or(font) } else { font },
                            t.style,
                            placement,
                        )
                    },
                );
                return;
            }
            textm::draw::walk_pair(
                &mut face,
                companion.as_mut(),
                Codepoints(visual),
                t.style,
                t.tracking,
                false,
                &mut select,
                &mut |placement, _| {
                    #[cfg(feature = "strip-spike")]
                    if let Some(s) = self.strip.as_mut() {
                        s.stats.glyphs += 1;
                        if s.prepare {
                            let target = &(*self.paint).target;
                            if placement.glyph.is_null() {
                                s.unbounded(target);
                                #[cfg(feature = "reader-strips")]
                                if let Some(plan) = self.plan.as_mut() {
                                    plan.unbounded(target.height);
                                }
                            } else {
                                let g = (*(*self.paint).source.font).decode(placement.glyph);
                                let n = i32::from(placement.scale_num);
                                let d = i32::from(placement.scale_den).max(1);
                                let left = t.x + placement.x + i32::from(g.left) * n / d;
                                let top = t.y + baseline + placement.y - i32::from(g.top) * n / d;
                                let rect = xp_core::glyph::Clip {
                                    left,
                                    top,
                                    right: left + (i32::from(g.width) * n + d - 1) / d,
                                    bottom: top + (i32::from(g.height) * n + d - 1) / d,
                                };
                                s.add(target, rect);
                                #[cfg(feature = "reader-strips")]
                                if let Some(plan) = self.plan.as_mut() {
                                    plan.add(target, rect);
                                }
                            }
                            return;
                        }
                    }
                    if let Some(observer) = self.observer {
                        observer(
                            self.services.context(),
                            &placement,
                            (*self.paint).x,
                            (*self.paint).y,
                        );
                    }
                    let kind = if placement.scale_num != placement.scale_den {
                        Kind::Coverage
                    } else {
                        Kind::Normal
                    };
                    #[cfg(feature = "display-uc8253")]
                    if let Some(Recording::Preview(plan)) = self.recording.as_mut() {
                        // A cache miss can return scratch pixels. Copy them before the next lookup.
                        crate::textm::resolve_glyph(
                            self.paint,
                            self.services.context(),
                            self.services.miss(),
                            placement,
                            kind,
                            256,
                            |draw, bits| {
                                if plan
                                    .glyph(draw, bits, false, &(*self.paint).target)
                                    .is_none()
                                {
                                    plan.refuse();
                                }
                            },
                        );
                        return;
                    }
                    paint_glyph(
                        self.paint,
                        self.services.context(),
                        self.services.miss(),
                        placement,
                        kind,
                        256,
                    );
                },
            );
        }
    }
}
impl<R: Resources> Canvas for Renderer<'_, R> {
    #[cfg(feature = "strip-spike")]
    fn element(&mut self, index: u16, e: page::Element<'_>, x: i32, y: i32) -> bool {
        match self.strip.as_mut() {
            Some(s) => unsafe { s.element(&(*self.paint).target, index, e, x, y) },
            None => true,
        }
    }

    fn scanning(&self) -> bool {
        unsafe { (*self.paint).target.scanning != 0 }
    }
    fn font(&mut self, requested: i32, section: i32) -> i32 {
        #[cfg(feature = "display-uc8253")]
        if self.recording.is_some() && requested != section && !self.engine.exists(requested) {
            self.recording.as_mut().unwrap().refuse();
            return section;
        }
        if requested == section
            || self.engine.exists(requested)
            || unsafe { self.services.ensure(requested) }
        {
            requested
        } else {
            section
        }
    }
    fn ascent(&self, font: i32) -> i32 {
        self.engine.face(font).ascender(0)
    }
    fn advance(&self, t: Text<'_>, mode: MeasureMode) -> i32 {
        #[cfg(feature = "display-uc8253")]
        if let Some(Recording::Gray(plan)) = self.recording.as_ref() {
            if !plan.valid()
                || (plan.buffered() && textm::native::needs_bidi_workspace(t.bytes, t.direction))
            {
                plan.reject_item();
                return 0;
            }
        }
        self.engine
            .advance(t.font, t.bytes, t.style, t.tracking, t.direction, mode)
    }
    fn top(&self, font: i32, cp: u32, style: u8) -> Option<i32> {
        textm::codepoint_metrics(&mut self.engine.face(font), cp, style).map(|(_, top)| top)
    }
    fn displayed(&mut self, t: &Text<'_>, visual: &[u8]) {
        let font = self.engine.resolve(t.font, t.bytes, t.style);
        #[cfg(feature = "reader-strips")]
        {
            self.record_command(page_plan::Command::text(*t));
            #[cfg(feature = "complex-shaping")]
            if let Some(plan) = self.plan.as_mut() {
                plan.keep_visual(font, visual);
            }
        }
        self.paint_visual(t, font, visual);
    }
    #[optimize(speed)]
    fn text(&mut self, t: &Text<'_>) {
        #[cfg(feature = "reader-strips")]
        self.record_command(page_plan::Command::text(*t));
        if t.bytes.is_empty() || t.bytes[0] == 0 {
            return;
        }
        #[cfg(feature = "display-uc8253")]
        if let Some(Recording::Gray(plan)) = self.recording.as_mut() {
            // Frozen plans resolve visual order once, before the first strip.
            if !plan.valid()
                || (plan.buffered() && textm::native::needs_bidi_workspace(t.bytes, t.direction))
            {
                plan.reject_item();
                return;
            }
        }
        let font = self.engine.resolve(t.font, t.bytes, t.style);
        textm::native::with_font_visual(
            self.provider,
            font,
            t.style,
            t.bytes,
            t.direction,
            |visual| {
                #[cfg(all(feature = "reader-strips", feature = "complex-shaping"))]
                if textm::native::needs_shaping(visual) || textm::native::needs_shaping(t.bytes) {
                    if let Some(plan) = self.plan.as_mut() {
                        plan.keep_visual(font, visual);
                    }
                }
                self.paint_visual(t, font, visual);
            },
        );
    }
    fn end_line(&mut self) {
        self.flush_scan();
    }
    fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, shade: bool) {
        #[cfg(feature = "display-uc8253")]
        if let Some(recording) = self.recording.as_mut() {
            let target = unsafe { &(*self.paint).target };
            match recording {
                Recording::Gray(plan) => plan.rect(target, x, y, w, h, shade),
                Recording::Preview(plan) => {
                    use xp_ui::scene::{Command, Kind, Rect};
                    let (Ok(x), Ok(y), Ok(w), Ok(h)) =
                        (x.try_into(), y.try_into(), w.try_into(), h.try_into())
                    else {
                        return plan.refuse();
                    };
                    let command = Command {
                        kind: Kind::Fill as u8,
                        paint: if shade { 2 } else { 0 },
                        rect: Rect { x, y, w, h },
                        ..Command::default()
                    };
                    unsafe {
                        crate::ui_plan::xp_ui_plan_shape(
                            plan,
                            &command,
                            target.clip,
                            target.orientation,
                        );
                    }
                }
            }
            return;
        }
        #[cfg(feature = "reader-strips")]
        self.record_command(page_plan::Command::rect(x, y, w, h, shade));
        #[cfg(feature = "strip-spike")]
        if let Some(s) = self.strip.as_mut() {
            if s.prepare {
                unsafe {
                    s.add(
                        &(*self.paint).target,
                        xp_core::glyph::Clip {
                            left: x,
                            top: y,
                            right: x + w,
                            bottom: y + h,
                        },
                    );
                }
                return;
            }
        }
        unsafe {
            let target = &(*self.paint).target;
            if target.buffer.is_null() {
                return;
            }
            let buffer = slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
            #[cfg(feature = "strip-spike")]
            if self.strip.is_some() && !shade {
                use embedded_graphics_core::{
                    draw_target::DrawTarget,
                    geometry::{Point, Size},
                    pixelcolor::BinaryColor,
                    primitives::Rectangle,
                };
                // Descriptor ownership stays with GlyphPaint; the target borrows its pixel loan.
                let descriptor = core::ptr::read(target);
                if let Some(mut strip) = xp_core::strip::Strip::new(descriptor, buffer) {
                    let _ = strip.fill_solid(
                        &Rectangle::new(
                            Point::new(x, y),
                            Size::new(w.max(0) as u32, h.max(0) as u32),
                        ),
                        BinaryColor::Off,
                    );
                }
                return;
            }
            let mut surface = Surface::from_validated(target, buffer);
            if shade {
                surface.css_background(x, y, w, h);
            } else {
                surface.fill(x, y, w, h, true);
            }
        }
    }
    fn scaled(&mut self, font: i32, text: &[u8], style: u8, scale: i32, mut x: i32, y: i32) {
        #[cfg(feature = "display-uc8253")]
        if let Some(Recording::Preview(plan)) = self.recording.as_mut() {
            return plan.refuse();
        }
        #[cfg(feature = "reader-strips")]
        self.record_command(page_plan::Command::scaled(font, text, style, scale, x, y));
        #[cfg(feature = "strip-spike")]
        if let Some(s) = self.strip.as_mut() {
            if s.prepare {
                unsafe {
                    s.unbounded(&(*self.paint).target);
                }
                return;
            }
        }
        if scale <= 0 {
            return;
        }
        if self.scanning() {
            self.record(font, style, text);
            return;
        }
        unsafe {
            if !self.select(font, style) {
                return;
            }
            for cp in Codepoints(text) {
                (*self.paint).x = x;
                (*self.paint).y = y;
                #[cfg(feature = "display-uc8253")]
                if let Some(Recording::Gray(plan)) = self.recording.as_mut() {
                    let mut face = DrawingFace::new(self.slot, self.provider, font);
                    #[cfg(feature = "band-only")]
                    face.use_resident_fallback(self.engine);
                    if let Some(glyph) = face.glyph(cp, style) {
                        plan.scaled(&*self.paint, face.glyph_pointer(cp), scale);
                        x += textm::to_pixel(i32::from(glyph.advance).wrapping_mul(scale) / 256);
                    }
                    continue;
                }
                x += crate::textm::xp_native_draw_scaled_pixels(
                    self.provider,
                    font,
                    cp,
                    style,
                    scale,
                    self.slot,
                    self.services.context(),
                    self.paint,
                    self.services.miss(),
                );
            }
        }
    }
    fn image(&mut self, i: u16, x: i32, y: i32, placeholder: bool) {
        #[cfg(feature = "display-uc8253")]
        if let Some(recording) = self.recording.as_mut() {
            match recording {
                Recording::Gray(plan) => {
                    plan.image(self.page, i, unsafe { &(*self.paint).target }, x, y)
                }
                Recording::Preview(plan) => plan.refuse(),
            }
            return;
        }
        #[cfg(feature = "reader-strips")]
        self.record_command(page_plan::Command::image(i, x, y, placeholder));
        self.flush_scan();
        #[cfg(feature = "strip-spike")]
        if self.strip.as_ref().is_some_and(|s| s.prepare) {
            return;
        }
        unsafe {
            self.services.image(i, x, y, placeholder);
        }
        // Image decoders may evict font caches before the next text element.
        self.slot = ptr::null();
    }
}
#[allow(clippy::too_many_arguments)]
#[optimize(speed)]
unsafe fn render<R: Resources>(
    arena: *const u8,
    len: usize,
    engine: &Engine,
    services: *const R,
    paint: *mut GlyphPaint,
    font: i32,
    x: i32,
    y: i32,
    mode: u8,
    observer: Option<Observer>,
    #[cfg(feature = "display-uc8253")] recording: Option<Recording<'_>>,
    #[cfg(feature = "strip-spike")] strip: Option<strip_state::State<'_>>,
) -> u32 {
    let Ok(page) = page::Page::open(slice::from_raw_parts(arena, len)) else {
        return 1;
    };
    let mode = match mode {
        0 => Mode::All,
        1 => Mode::Images,
        2 => Mode::Placeholders,
        _ => return 1,
    };
    let mut renderer = Renderer {
        engine,
        provider: engine.provider(),
        services: &*services,
        paint,
        slot: ptr::null(),
        font: 0,
        style: 0,
        scan: [0; SCAN],
        scan_len: 0,
        scan_font: 0,
        scan_style: 0,
        observer,
        #[cfg(feature = "display-uc8253")]
        recording,
        #[cfg(feature = "display-uc8253")]
        page,
        #[cfg(feature = "reader-strips")]
        plan: None,
        #[cfg(feature = "strip-spike")]
        strip,
    };
    u32::from(page::render::page(page, &mut renderer, font, x, y, mode).is_err())
}
// The chapter host renderer has synthetic metrics and no framebuffer. Observe
// primitive ordering through the production traversal, rather than reimplement it.
#[cfg(feature = "chapter-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_page_render_rects(
    arena: *const u8,
    len: usize,
    context: *mut c_void,
    rect: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, u8),
    text: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, u8, i32),
    x: i32,
    y: i32,
    mode: u8,
) {
    struct Observer {
        context: *mut c_void,
        text: unsafe extern "C" fn(*mut c_void, i32, *const u8, usize, u8, i32),
        rect: unsafe extern "C" fn(*mut c_void, i32, i32, i32, i32, u8),
    }
    impl Canvas for Observer {
        fn scanning(&self) -> bool {
            false
        }
        fn font(&mut self, id: i32, _: i32) -> i32 {
            id
        }
        fn ascent(&self, _: i32) -> i32 {
            12
        }
        fn advance(&self, text: Text<'_>, _: MeasureMode) -> i32 {
            let mut pos = 0;
            let mut width = 0;
            let mut previous = 0;
            while let Some(cp) = xp_core::utf8::next(text.bytes, &mut pos) {
                if xp_core::text::combining(cp) {
                    continue;
                }
                width += 8;
                if previous != 0 && previous != 32 && cp != 32 {
                    width += i32::from(text.tracking);
                }
                previous = cp;
            }
            width
        }
        fn top(&self, _: i32, _: u32, _: u8) -> Option<i32> {
            Some(10)
        }
        fn text(&mut self, text: &Text<'_>) {
            unsafe {
                (self.text)(
                    self.context,
                    text.x,
                    text.bytes.as_ptr(),
                    text.bytes.len(),
                    text.style,
                    text.direction,
                )
            }
        }
        fn end_line(&mut self) {}
        fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, shade: bool) {
            unsafe {
                (self.rect)(self.context, x, y, w, h, u8::from(shade));
            }
        }
        fn scaled(&mut self, _: i32, _: &[u8], _: u8, _: i32, _: i32, _: i32) {}
        fn image(&mut self, _: u16, _: i32, _: i32, _: bool) {}
    }
    if let Ok(page) = page::Page::open(slice::from_raw_parts(arena, len)) {
        let mut observer = Observer {
            context,
            rect,
            text,
        };
        let mode = match mode {
            1 => Mode::Images,
            2 => Mode::Placeholders,
            _ => Mode::All,
        };
        let _ = page::render::page(page, &mut observer, 0, x, y, mode);
    }
}
