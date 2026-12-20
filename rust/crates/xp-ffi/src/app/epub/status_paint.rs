use super::{abi::XpEpubStatus, app_abi::Text};
use crate::{
    page_render::direct::{xp_native_render_target, Target},
    text_run::Run,
};
use core::{mem::MaybeUninit, ptr, slice};
use xp_core::glyph::{GlyphTarget, Surface};
use xp_ui::{
    network::wifi_resources::{text::truncate_joined, SmallZ},
    reader::status::{self, Facts, Layout},
};

// End each framebuffer loan before text rendering creates its own pixel loan.
unsafe fn shapes(target: &GlyphTarget, paint: impl FnOnce(&mut Surface<'_>)) {
    let buffer = slice::from_raw_parts_mut(target.buffer, target.buffer_len as usize);
    if let Some(mut surface) = Surface::new(target, buffer) {
        paint(&mut surface);
    }
}
#[cfg(not(feature = "app-test"))]
#[inline(never)]
pub(super) unsafe fn paint(f: &Facts, value: &XpEpubStatus) {
    let mut target = MaybeUninit::uninit();
    let has_cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let mut target = target.assume_init();
    if target.glyphs.buffer.is_null() || !target.glyphs.valid() {
        return;
    }
    paint_target(f, value, &mut target, has_cache);
}
#[inline(never)]
pub(crate) unsafe fn paint_target(
    f: &Facts,
    v: &XpEpubStatus,
    target: &mut Target,
    has_cache: bool,
) -> bool {
    // The shared page snapshot omits scan state; native status primitives use it.
    target.glyphs.scanning = if has_cache {
        crate::font_runtime::scanning(target.fonts)
    } else {
        0
    };
    let run = Run::new(target, has_cache);
    let mut layout = Layout::new(f);
    progress(&run, f, v, &mut layout);
    if f.show_battery != 0 {
        let text = status::progress_text(0, 0, f32::from(f.battery_percent), false, true);
        let y = run.battery_y(f.font, layout.text_y, f.battery_height);
        if f.show_battery_percent != 0 {
            run.draw(
                f.font,
                layout.left + f.battery_width + 4,
                layout.text_y,
                text.as_z(),
            );
        }
        shapes(&target.glyphs, |s| battery(s, f, layout.left, y));
        let width = if f.show_battery_percent != 0 {
            run.width(f.font, text.as_z())
        } else {
            0
        };
        layout.battery(f.battery_width, width, f.show_battery_percent != 0);
    }
    if f.clock_mode != 0 && f.clock_available != 0 && f.clock_valid != 0 {
        let width = run.width(f.font, &f.clock);
        let x = layout.clock(width, f.clock_mode);
        run.draw(f.font, x, layout.text_y, &f.clock);
    }
    if f.text_lane() && v.bookmarked != 0 {
        let x = layout.bookmark();
        shapes(&target.glyphs, |s| bookmark(s, f, x, layout.text_y));
    }
    title(&run, f, &layout, v.title, v.y_offset)
}
trait StatusOutput {
    fn metrics(&self) -> &Run<'_>;
    unsafe fn text(&self, font: i32, x: i32, y: i32, value: &[u8]);
    unsafe fn rect(&self, x: i32, y: i32, w: i32, h: i32);
}
impl StatusOutput for Run<'_> {
    fn metrics(&self) -> &Run<'_> {
        self
    }
    unsafe fn text(&self, font: i32, x: i32, y: i32, value: &[u8]) {
        self.draw(font, x, y, value)
    }
    unsafe fn rect(&self, x: i32, y: i32, w: i32, h: i32) {
        shapes(&self.target.glyphs, |s| s.fill(x, y, w, h, true));
    }
}
#[inline(always)]
unsafe fn progress(run: &impl StatusOutput, f: &Facts, v: &XpEpubStatus, layout: &mut Layout) {
    let show_percent = f.show_percent != 0 && v.book_progress >= 0.0;
    if f.show_count != 0 || show_percent {
        let progress = status::progress_text(
            v.page,
            v.pages,
            v.book_progress,
            f.show_count != 0,
            show_percent,
        );
        let width = run.metrics().width(f.font, progress.as_z());
        let estimate = v.building != 0 && f.show_count != 0;
        let estimate_width = if estimate {
            run.metrics().width(f.estimate_font, b"~\0")
        } else {
            0
        };
        let x = layout.progress(width, estimate_width, estimate);
        if estimate {
            run.text(
                f.estimate_font,
                x,
                layout.text_y
                    + (run.metrics().height(f.font) - run.metrics().height(f.estimate_font)) / 2,
                b"~\0",
            );
        }
        run.text(
            f.font,
            x + estimate_width + if estimate { 2 } else { 0 },
            layout.text_y,
            progress.as_z(),
        );
    }
    if let Some((x, y, w, h)) = status::bar(f, v.page, v.pages, v.book_progress) {
        run.rect(x, y, w, h);
    }
}
#[inline(always)]
unsafe fn bookmark(s: &mut Surface<'_>, f: &Facts, x: i32, text_y: i32) {
    let bits = slice::from_raw_parts(f.bookmark, 28);

    for y in 0..14 {
        for col in 0..16 {
            s.pixel(
                x + col,
                text_y + 5 + y,
                bits[(y * 2 + col / 8) as usize] & (1 << (7 - col % 8)) != 0,
            );
        }
    }
}
unsafe fn title(
    run: &impl StatusOutput,
    f: &Facts,
    layout: &Layout,
    text: Text,
    y_offset: i32,
) -> bool {
    let text = text.bytes().unwrap_or_default();
    let text = &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())];
    if text.is_empty() {
        return true;
    }
    let mut scratch: SmallZ = SmallZ::new();
    let Some(capacity) = text.len().checked_add(if text.len() > 15 { 3 } else { 0 }) else {
        return false;
    };
    if scratch
        .try_reserve(capacity)
        .and_then(|_| scratch.write_joined(&[text]))
        .is_err()
    {
        return false;
    }
    let mut width = run.metrics().width(f.font, scratch.as_z());
    let (margin, available) = layout.title_space(f, width);
    if width > available {
        let Some(capacity) = text.len().checked_add(3) else {
            return false;
        };
        if scratch
            .try_reserve(if available > 0 { capacity } else { 0 })
            .and_then(|_| {
                truncate_joined(&mut scratch, &[], text, available, |bytes| {
                    run.metrics().width(f.font, bytes)
                })
            })
            .is_err()
        {
            return false;
        }
        width = run.metrics().width(f.font, scratch.as_z());
    }
    run.text(
        f.font,
        margin + f.horizontal_margin + f.margin_left + (available - width) / 2,
        layout.text_y - y_offset,
        scratch.as_z(),
    );
    true
}
fn battery(s: &mut Surface<'_>, f: &Facts, x: i32, y: i32) {
    battery_spans(s, f, x, y, Surface::fill, |s, x, y| s.pixel(x, y, true));
}

fn battery_spans<T>(
    target: &mut T,
    f: &Facts,
    x: i32,
    y: i32,
    fill: impl Fn(&mut T, i32, i32, i32, i32, bool),
    pixel: impl Fn(&mut T, i32, i32),
) {
    let (w, h) = (f.battery_width, f.battery_height);
    for (dx, dy, width, height) in [
        (1, 0, w - 3, 1),
        (1, h - 1, w - 3, 1),
        (0, 1, 1, h - 2),
        (w - 2, 1, 1, h - 2),
        (w, 4, 1, h - 8),
    ] {
        fill(target, x + dx, y + dy, width, height, true);
    }
    pixel(target, x + w - 1, y + 3);
    pixel(target, x + w - 1, y + h - 4);
    if f.battery_style != 0 {
        if f.charging != 0 {
            fill(target, x + 2, y + 2, w - 5, h - 4, true);
        } else {
            for (threshold, dx) in [(10, 2), (40, 6), (70, 10)] {
                if f.battery_percent > threshold {
                    fill(target, x + dx, y + 2, 3, h - 4, true);
                }
            }
        }
    } else {
        if w <= 5 || h <= 4 {
            return;
        }
        let mut width = (i32::from(f.battery_percent) * (w - 5) / 100 + 1).min(w - 5);
        if f.charging != 0 {
            width = width.max(8.min(w - 5));
        }
        fill(target, x + 2, y + 2, width, h - 4, true);
    }
    if f.charging != 0 {
        for (dy, (dx, width)) in [
            (4, 2),
            (3, 2),
            (2, 4),
            (3, 2),
            (2, 2),
            (1, 4),
            (2, 2),
            (1, 2),
        ]
        .into_iter()
        .enumerate()
        {
            fill(target, x + 4 + dx, y + 2 + dy as i32, width, 1, false);
        }
    }
}

#[cfg(feature = "app-test")]
#[no_mangle]
pub unsafe extern "C" fn xp_app_test_reader_status(
    facts: *const Facts,
    value: *const XpEpubStatus,
) -> u8 {
    let mut target = MaybeUninit::uninit();
    let has_cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    u8::from(paint_target(
        &*facts,
        &*value,
        &mut target.assume_init(),
        has_cache,
    ))
}

#[cfg(feature = "display-uc8253")]
pub(crate) mod prepared;

// The Settings preview ends above the button hints and does not extend its
// progress bar into the reader's lower bezel.
#[cfg(not(any(feature = "app-test", feature = "band-only")))]
#[inline(never)]
pub(in crate::app) unsafe fn preview(mut facts: Facts, title: Text) {
    let mut target = MaybeUninit::uninit();
    let has_cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let mut target = target.assume_init();
    if target.glyphs.buffer.is_null() || !target.glyphs.valid() {
        return;
    }
    if let Some(r) = xp_ui::settings::view::preview_bar(&facts) {
        shapes(&target.glyphs, |s| {
            s.fill(r.x.into(), r.y.into(), r.w.into(), r.h.into(), true)
        });
    }
    facts.bar_mode = 2;
    let sample = XpEpubStatus {
        title,
        book_progress: 75.,
        page: 8,
        pages: 32,
        y_offset: 0,
        bookmarked: 0,
        building: 0,
    };
    paint_target(&facts, &sample, &mut target, has_cache);
}
