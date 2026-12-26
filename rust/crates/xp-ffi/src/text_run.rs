//! Synchronous Rust text runs over the existing font owner and pixel target.
use crate::page_render::direct::{xp_native_render_target, Target};
use crate::{
    font_registry::{self, Owner},
    font_runtime, font_sd, textm,
};
use core::{ffi::c_void, mem::MaybeUninit, ptr};
#[cfg(feature = "display-uc8253")]
use xp_core::glyph::{Bitmap, BitmapSource, Draw};
use xp_core::{
    font::raw::FontData,
    textm::native::{DiagnosticEvent, Engine},
};

/// Paint the reader's single-line error without changing the renderer's clip.
#[inline(never)]
pub(crate) unsafe fn reader_error(
    command: &xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
    text: &[u8],
) {
    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let mut target = target.assume_init();
    let bounds = &mut target.glyphs.clip;
    bounds.left = bounds.left.max(i32::from(clip.x));
    bounds.top = bounds.top.max(i32::from(clip.y));
    bounds.right = bounds.right.min(i32::from(clip.x) + i32::from(clip.w));
    bounds.bottom = bounds.bottom.min(i32::from(clip.y) + i32::from(clip.h));
    bounds.right = bounds.right.max(bounds.left);
    bounds.bottom = bounds.bottom.max(bounds.top);
    target.glyphs.scanning = if cache {
        font_runtime::scanning(target.fonts)
    } else {
        0
    };
    Run::new(&target, cache).draw_styled(
        command.font,
        i32::from(command.rect.x),
        i32::from(command.rect.y),
        text,
        command.style,
        command.paint != 1,
    );
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_reader_error(
    command: *const xp_ui::scene::Command,
    clip: xp_ui::scene::Rect,
    text: *const u8,
    len: usize,
) {
    reader_error(&*command, clip, core::slice::from_raw_parts(text, len));
}

pub(crate) struct Run<'a> {
    pub target: &'a Target,
    engine: Engine,
    has_cache: bool,
}
#[repr(C)]
struct Context {
    glyphs: font_runtime::GlyphContext,
    paint: *mut textm::GlyphPaint,
    font: i32,
    fallback: bool,
    has_cache: bool,
    style: u8,
}
impl<'a> Run<'a> {
    pub unsafe fn new(target: &'a Target, has_cache: bool) -> Self {
        Self {
            target,
            engine: Engine::new(font_registry::xp_font_registry_provider(
                target.fonts.cast(),
            )),
            has_cache,
        }
    }
    #[cfg(any(
        feature = "simple-band-compare",
        all(feature = "display-uc8253", target_os = "none")
    ))]
    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn replay(
        &self,
        font: i32,
        resolved: i32,
        x: i32,
        y: i32,
        text: &[u8],
        style: u8,
        black: bool,
    ) {
        if text.is_empty() {
            return;
        }
        self.positioned(
            font,
            resolved,
            x,
            y,
            text.len(),
            style,
            black,
            |provider, resolved, len, context, paint| {
                textm::draw_pixels(
                    provider,
                    resolved,
                    text.as_ptr(),
                    len,
                    style,
                    0,
                    -1,
                    0,
                    context,
                    prepare,
                    paint,
                    font_runtime::xp_font_glyph_miss,
                    None,
                );
            },
        );
    }
    pub fn width(&self, font: i32, text: &[u8]) -> i32 {
        self.width_styled(font, text, 0)
    }
    pub fn width_styled(&self, font: i32, text: &[u8], style: u8) -> i32 {
        self.engine.width(font, text, style, -1)
    }
    pub unsafe fn height(&self, font: i32) -> i32 {
        let data = Owner::data(self.target.fonts, font, 0);
        if data.is_null() {
            font_registry::report(
                self.target.fonts,
                DiagnosticEvent::MissingFont as u32,
                font as u32,
            );
            0
        } else {
            i32::from((*data).advance_y)
        }
    }
    pub unsafe fn battery_y(&self, font: i32, y: i32, height: i32) -> i32 {
        let data = Owner::data(self.target.fonts, font, 0);
        if !data.is_null() {
            let glyph = crate::font::xp_font_lookup(data, u32::from(b'0'));
            if !glyph.is_null() {
                let glyph = (*data).decode(glyph);
                return y + (*data).ascender - i32::from(glyph.top)
                    + (i32::from(glyph.height) - height) / 2;
            }
        }
        y + 6
    }
    pub unsafe fn draw(&self, font: i32, x: i32, y: i32, text: &[u8]) {
        self.draw_styled(font, x, y, text, 0, true);
    }
    #[allow(clippy::too_many_arguments)]
    pub unsafe fn draw_styled(
        &self,
        font: i32,
        x: i32,
        y: i32,
        text: &[u8],
        style: u8,
        black: bool,
    ) {
        self.paint_styled(font, x, y, text, style, black, ptr::null_mut());
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) unsafe fn paint_styled(
        &self,
        font: i32,
        x: i32,
        y: i32,
        text: &[u8],
        style: u8,
        black: bool,
        plan: *mut c_void,
    ) {
        self.with_glyph_context(
            font,
            x,
            y,
            text,
            style,
            black,
            |provider, resolved, len, context, paint| {
                #[cfg(all(feature = "display-uc8253", target_os = "none"))]
                if !plan.is_null() {
                    // The first field is the same glyph context as the native run. This miss
                    // handler also enables file-backed UI glyph placements during recording.
                    textm::xp_ui_plan_text(
                        &mut *plan.cast(),
                        provider,
                        resolved,
                        text.as_ptr(),
                        len,
                        style,
                        0,
                        -1,
                        0,
                        context,
                        prepare,
                        paint,
                        font_runtime::xp_font_glyph_miss,
                        crate::app::text_paint::XP_APP_TEXT_FACTS.flash,
                    );
                    return;
                }
                let _ = plan;
                textm::draw_pixels(
                    provider,
                    resolved,
                    text.as_ptr(),
                    len,
                    style,
                    0,
                    -1,
                    0,
                    context,
                    prepare,
                    paint,
                    font_runtime::xp_font_glyph_miss,
                    None,
                );
            },
        );
    }

    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    #[inline(never)]
    pub(crate) unsafe fn paint_sides(
        font: i32,
        kind: u8,
        width: i16,
        edge: bool,
        recording: impl FnOnce(*mut c_void) -> *mut c_void,
    ) {
        // SAFETY: the keyboard leaf owns the renderer scope, clip and plan
        // through direct fallback or capture of both arrows.
        let mut target = core::mem::MaybeUninit::uninit();
        let cache = crate::page_render::direct::xp_native_render_target(target.as_mut_ptr()) != 0;
        let target = target.assume_init_ref();
        let plan = recording(target.native);
        let plan = plan.cast::<crate::ui_plan::Plan>();
        let run = Run::new(target, plan.is_null() && cache);
        let glyphs = &target.glyphs;
        xp_ui::side::keyboard(
            xp_ui::theme::Theme::installed(kind),
            width,
            edge,
            |shape| {
                if plan.is_null() {
                    if glyphs.scanning == 0 && !glyphs.buffer.is_null() && glyphs.strip != 0 {
                        let data = core::slice::from_raw_parts_mut(
                            glyphs.buffer,
                            glyphs.buffer_len as usize,
                        );
                        if let Some(mut strip) =
                            xp_core::strip::Strip::new(core::ptr::read(glyphs), data)
                        {
                            xp_ui::draw::geometry(&mut strip, &shape);
                        }
                    }
                    return;
                }
                crate::ui_plan::xp_ui_plan_shape(
                    &mut *plan,
                    &shape,
                    glyphs.clip,
                    glyphs.orientation,
                );
            },
            |text, centered| {
                let advance = run.width(font, text);
                let ascender = if centered {
                    crate::font_registry::Owner::data(target.fonts, font, 0)
                        .as_ref()
                        .map_or(0, |f| f.ascender)
                } else {
                    0
                };
                (advance, ascender)
            },
            |text, x, y| {
                // A clockwise origin is already on the baseline and uses LTR.
                let resolved = run.engine.resolve(font, text, 0);
                run.positioned(
                    font,
                    resolved,
                    x,
                    y,
                    text.len(),
                    0,
                    true,
                    |provider, id, len, context, paint| {
                        if plan.is_null() {
                            textm::draw_pixels(
                                provider,
                                id,
                                text.as_ptr(),
                                len,
                                0,
                                0,
                                0,
                                1,
                                context,
                                prepare,
                                paint,
                                font_runtime::xp_font_glyph_miss,
                                None,
                            );
                            return;
                        }
                        textm::xp_ui_plan_text(
                            &mut *plan,
                            provider,
                            id,
                            text.as_ptr(),
                            len,
                            0,
                            0,
                            0,
                            1,
                            context,
                            prepare,
                            paint,
                            font_runtime::xp_font_glyph_miss,
                            crate::app::text_paint::XP_APP_TEXT_FACTS.flash,
                        );
                    },
                );
            },
        );
    }

    #[cfg(feature = "display-uc8253")]
    pub(crate) unsafe fn record(
        &self,
        plan: &mut crate::ui_plan::Plan,
        font: i32,
        x: i32,
        y: i32,
        text: &[u8],
    ) {
        // The status title may use a mutable fallback. Copy its resolved coverage.
        extern "C" fn copy_pixels(_: *const u8) -> bool {
            false
        }
        self.with_glyph_context(
            font,
            x,
            y,
            text,
            0,
            true,
            |provider, resolved, len, context, paint| {
                textm::xp_ui_plan_text(
                    plan,
                    provider,
                    resolved,
                    text.as_ptr(),
                    len,
                    0,
                    0,
                    -1,
                    0,
                    context,
                    prepare,
                    paint,
                    miss,
                    copy_pixels,
                );
            },
        );
    }

    #[inline(always)]
    unsafe fn with_glyph_context(
        &self,
        font: i32,
        x: i32,
        y: i32,
        text: &[u8],
        style: u8,
        black: bool,
        paint_run: impl FnOnce(
            &xp_core::textm::native::Provider,
            i32,
            usize,
            *mut c_void,
            &mut textm::GlyphPaint,
        ),
    ) {
        let len = text.iter().position(|&x| x == 0).unwrap_or(text.len());
        if len == 0 {
            return;
        }
        let (resolved, baseline) = self.place(font, &text[..len], style);
        self.positioned(
            font,
            resolved,
            x,
            y + baseline,
            len,
            style,
            black,
            paint_run,
        );
    }

    pub(crate) unsafe fn place(&self, font: i32, text: &[u8], style: u8) -> (i32, i32) {
        let resolved = self.engine.resolve(font, text, style);
        let data = Owner::data(self.target.fonts, resolved, 0);
        let mut baseline = if data.is_null() { 0 } else { (*data).ascender };
        if resolved != font {
            baseline += (self.height(font) - self.height(resolved)) / 2;
        }
        (resolved, baseline)
    }

    #[allow(clippy::too_many_arguments)]
    #[inline(always)]
    unsafe fn positioned(
        &self,
        font: i32,
        resolved: i32,
        x: i32,
        y: i32,
        len: usize,
        style: u8,
        black: bool,
        paint_run: impl FnOnce(
            &xp_core::textm::native::Provider,
            i32,
            usize,
            *mut c_void,
            &mut textm::GlyphPaint,
        ),
    ) {
        let mut paint = textm::GlyphPaint {
            target: ptr::read(&self.target.glyphs),
            source: core::mem::zeroed(),
            x,
            y,
            state: u8::from(black),
        };
        let mut context = Context {
            glyphs: font_runtime::GlyphContext {
                owner: self.target.fonts,
                slot: ptr::null(),
            },
            paint: &mut paint,
            font: resolved,
            fallback: resolved != font,
            has_cache: self.has_cache,
            style,
        };
        let provider = font_registry::xp_font_registry_provider(self.target.fonts.cast());
        paint_run(
            &provider,
            resolved,
            len,
            ptr::from_mut(&mut context).cast(),
            &mut paint,
        );
    }
}
unsafe extern "C" fn prepare(
    raw: *mut c_void,
    text: *const u8,
    len: usize,
) -> *const *const FontData {
    let c = &mut *raw.cast::<Context>();
    if c.has_cache && font_runtime::scanning(c.glyphs.owner) != 0 {
        font_runtime::record_bytes(
            c.glyphs.owner,
            c.font,
            core::slice::from_raw_parts(text, len),
            c.style,
        );
        return ptr::null();
    }
    if c.fallback {
        font_sd::resident(c.glyphs.owner, c.font, c.style, text, len, false);
    }
    c.glyphs.slot = Owner::slot(c.glyphs.owner, c.font, c.style);
    if c.glyphs.slot.is_null() {
        font_registry::report(
            c.glyphs.owner,
            DiagnosticEvent::MissingFont as u32,
            c.font as u32,
        );
        return ptr::null();
    }
    font_registry::xp_font_registry_source(
        c.glyphs.owner,
        c.glyphs.slot.read(),
        &mut (*c.paint).source,
    );
    c.glyphs.slot
}
#[cfg(feature = "display-uc8253")]
unsafe extern "C" fn miss(
    raw: *mut c_void,
    cp: u32,
    glyph: *const core::ffi::c_void,
    draw: *mut Draw,
    source: *mut BitmapSource,
) -> Bitmap {
    let c = &*raw.cast::<Context>();
    font_runtime::miss(c.glyphs.owner, c.glyphs.slot, cp, glyph, draw, source)
}
