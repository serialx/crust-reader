//! Synchronous App text over the renderer's live label pass, recording plan or pixel target.
extern crate alloc;

#[cfg(any(
    not(target_os = "none"),
    feature = "display-uc8253",
    feature = "simple-band-compare"
))]
pub(super) mod cursor;

use super::{
    abi,
    resources::Text,
    text_fit::{Fit, Measure},
};
use crate::{
    font_registry::Owner,
    page_render::direct::{xp_native_render_target, Target},
    text_run::Run,
};
use alloc::vec::Vec;
use core::{ffi::c_void, mem::MaybeUninit};
use xp_ui::scene::{Command, Rect};

#[cfg(any(
    feature = "simple-band-compare",
    all(feature = "display-uc8253", target_os = "none")
))]
pub(super) mod prepared;

#[cfg(any(target_os = "none", feature = "simple-band-compare"))]
#[repr(C)]
pub(crate) struct Facts {
    pub(super) begin_clear: unsafe extern "C" fn(*mut c_void),
    #[cfg(all(
        feature = "display-uc8253",
        any(target_os = "none", feature = "simple-band-compare")
    ))]
    pub(super) plan: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    pub(crate) flash: unsafe extern "C" fn(*const u8) -> bool,
}
#[cfg(any(target_os = "none", feature = "simple-band-compare"))]
extern "C" {
    pub(crate) static XP_APP_TEXT_FACTS: Facts;
}

// FreeInkUI uses the whole line box for non-ASCII labels.
pub(super) unsafe fn ink(
    run: &Run<'_>,
    font: i32,
    bold: u8,
    value: &[u8],
    native_metrics: bool,
) -> (i16, i16) {
    let h = run.height(font) as i16;
    let Some(face) = Owner::data(run.target.fonts, font, bold).as_ref() else {
        return (0, h);
    };
    // The SDK glyph overload used for ink has no decoder scratch for compact records.
    if native_metrics && face.compact {
        return (0, h);
    }
    let Some(regular) = Owner::data(run.target.fonts, font, 0).as_ref() else {
        return (0, h);
    };
    let (mut top, mut bottom) = (h, 0);
    for &b in value {
        if !b.is_ascii() {
            return (0, h);
        }
        let raw = crate::font::xp_font_lookup(face, b.into());
        if raw.is_null() {
            continue;
        }
        let glyph = face.decode(raw);
        if glyph.height > 0 {
            let y = regular.ascender as i16 - glyph.top;
            top = top.min(y);
            bottom = bottom.max(y + i16::from(glyph.height));
        }
    }
    if top < bottom {
        (top, bottom - top)
    } else {
        (0, h)
    }
}

// The caller holds the render lock and lends text.len bytes through the last glyph. Definition rows need no trailing NUL.
#[inline(never)]
pub(super) unsafe fn paint(c: &Command, clip: Rect, text: abi::Text) {
    let mut target = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr()) != 0;
    let target = target.assume_init_mut();
    let bytes = text.bytes().unwrap_or_default();
    let bytes = &bytes[..bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len())];
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    let plan = (XP_APP_TEXT_FACTS.plan)(target.native);
    #[cfg(not(all(feature = "display-uc8253", target_os = "none")))]
    let plan = core::ptr::null_mut();
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    let mut fitted = xp_ui::network::wifi_resources::SmallZ::new();
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    let bytes = if !plan.is_null()
        && c.kind == xp_ui::scene::Kind::TextHandle as u8
        && c.max_lines == 1
        && c.style <= 1
        && c.rect.w > 0
        && !bytes.is_empty()
        && crate::font_sd::control(target.fonts).face(c.font).is_some()
        && fit_title(target.fonts, c, bytes, &mut fitted)
    {
        fitted.as_bytes()
    } else {
        bytes
    };
    let bounds = &mut target.glyphs.clip;
    bounds.left = bounds.left.max(clip.x.into());
    bounds.top = bounds.top.max(clip.y.into());
    bounds.right = bounds
        .right
        .min(i32::from(clip.x) + i32::from(clip.w))
        .max(bounds.left);
    bounds.bottom = bounds
        .bottom
        .min(i32::from(clip.y) + i32::from(clip.h))
        .max(bounds.top);
    #[cfg(any(
        feature = "simple-band-compare",
        all(feature = "display-uc8253", target_os = "none")
    ))]
    if prepared::active(target.native) {
        prepared::paint(c, bytes, target, cache);
        return;
    }
    if cache {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
    }
    draw(c, bytes, target, cache, plan);
}

// Keep the font engine and wrapping scratch off the prepared replay stack.
#[inline(never)]
pub(super) unsafe fn draw(
    c: &Command,
    bytes: &[u8],
    target: &Target,
    cache: bool,
    plan: *mut c_void,
) {
    if bytes.is_empty() {
        return;
    }
    let run = Run::new(target, cache);
    let r = c.rect;
    if c.max_lines == 0 {
        run.paint_styled(
            c.font,
            r.x.into(),
            r.y.into(),
            bytes,
            c.style,
            c.paint != 1,
            plan,
        );
        return;
    }
    if r.w <= 0 || r.h <= 0 {
        return;
    }
    let style = c.style & 1;
    let (width, height) = metrics(&run, c);
    let mut lines = Vec::new();
    let count = if run.width_styled(c.font, bytes, style) <= width {
        1
    } else {
        // Keep one spare line for the hard split of a final over-wide glyph.
        let limit = usize::from(c.max_lines).min(bytes.len() + 1);
        if lines.try_reserve_exact(limit).is_err() {
            return;
        }
        lines.resize_with(limit, Text::default);
        let fit = Fit {
            services: Measure::Run(&run),
            font: c.font,
            width,
            bold: style != 0,
        };
        let Ok(n) = fit.wrap(bytes, &mut lines) else {
            return;
        };
        n
    };
    let mut y = first_top(c, count, height);
    for i in 0..count {
        let line = lines.get(i).map_or(bytes, Text::bytes);
        let (x, top) = align(&run, c, line, y);
        run.paint_styled(c.font, x, top, line, style, c.paint != 1, plan);
        y += height;
    }
}

unsafe fn metrics(run: &Run<'_>, c: &Command) -> (i32, i32) {
    let r = c.rect;
    // The native guide centers by ascender with two pixels between lines.
    let hint = c.kind == xp_ui::scene::Kind::HintText as u8;
    if hint {
        let ascender = Owner::data(run.target.fonts, c.font, 0)
            .as_ref()
            .map_or(0, |data| data.ascender);
        (i32::from(r.w) - 8, ascender + 2)
    } else {
        (i32::from(r.w), run.height(c.font))
    }
}

fn first_top(c: &Command, count: usize, height: i32) -> i32 {
    let r = c.rect;
    let slack_y = i32::from(r.h) - count as i32 * height;
    i32::from(r.y)
        + if c.kind == xp_ui::scene::Kind::HintText as u8 {
            ((slack_y + 2) / 2).max(1)
        } else {
            (slack_y / 2).max(0)
        }
}

unsafe fn align(run: &Run<'_>, c: &Command, line: &[u8], y: i32) -> (i32, i32) {
    let r = c.rect;
    let style = c.style & 1;
    let mut x = i32::from(r.x);
    let mut top = y;
    if c.kind == xp_ui::scene::Kind::HintText as u8 {
        x += (i32::from(r.w) - 1 - run.width(c.font, line)) / 2;
    } else if c.align != 0 {
        let slack = (i32::from(r.w) - run.width_styled(c.font, line, style)).max(0);
        x += if c.align == 1 { slack / 2 } else { slack };
    }
    if c.align == 1 && line.len() == 1 && line[0].is_ascii_digit() {
        if let Some(origin) = digit(run.target.fonts, c, line[0]) {
            (x, top) = origin;
        }
    }
    (x, top)
}

// Like the SDK, center a lone digit by its ink, including the left bearing.
pub(super) unsafe fn digit(owner: *const Owner, c: &Command, byte: u8) -> Option<(i32, i32)> {
    let data = Owner::data(owner, c.font, c.style & 1).as_ref()?;
    let raw = crate::font::xp_font_lookup(data, byte.into());
    if raw.is_null() {
        return None;
    }
    let g = data.decode(raw);
    let r = c.rect;
    if g.width == 0 || g.height == 0 || i16::from(g.width) > r.w || i16::from(g.height) > r.h {
        return None;
    }
    let asc = Owner::data(owner, c.font, 0).as_ref()?.ascender;
    Some((
        i32::from(r.x) + i32::from(r.w - i16::from(g.width)) / 2 - i32::from(g.left),
        i32::from(r.y) + i32::from(r.h - i16::from(g.height)) / 2 + i32::from(g.top) - asc,
    ))
}

#[cfg(any(
    all(feature = "display-uc8253", target_os = "none"),
    feature = "app-test"
))]
#[inline(never)]
unsafe fn fit_title(
    owner: *const Owner,
    c: &Command,
    bytes: &[u8],
    out: &mut xp_ui::network::wifi_resources::SmallZ,
) -> bool {
    use xp_ui::network::wifi_resources::text;
    let provider = crate::font_registry::xp_font_registry_provider(owner.cast());
    let limit = c.rect.w.into();
    let mut first = None;
    if out.try_reserve(bytes.len() + 3).is_err()
        || text::truncate(out, bytes, limit, |z| {
            let mut end = 0;
            let width = crate::textm::xp_native_title_width(
                &provider,
                c.font,
                z.as_ptr(),
                z.len() - 1,
                c.style,
                limit,
                &mut end,
            );
            first.get_or_insert(end);
            width
        })
        .is_err()
    {
        return false;
    }
    // Keep up to two displaced code points through the first overflow for the next title probe.
    let end = first.unwrap_or(0);
    if out.as_bytes() != bytes && out.len() >= 3 && end <= bytes.len() && end > out.len() - 3 {
        let start = out.len() - 3;
        let mut i = start;
        for _ in 0..2 {
            if i == end {
                break;
            }
            i += 1;
            while i < end && bytes[i] & 0xc0 == 0x80 {
                i += 1;
            }
        }
        let mut edge = [0u8; 9];
        if i - start < edge.len() {
            edge[..i - start].copy_from_slice(&bytes[start..i]);
            crate::font_runtime::screen::xp_font_screen_page_pixels(
                owner,
                c.font,
                edge.as_ptr().cast(),
                1 << c.style,
            );
        }
    }
    true
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// The fixture lends a live renderer, font services and terminated text for this call.
pub unsafe extern "C" fn xp_app_test_text_paint(
    _services: &abi::Resources,
    c: &Command,
    clip: Rect,
    text: abi::Text,
) {
    paint(c, clip, text);
}

#[cfg(feature = "app-test")]
#[no_mangle]
/// # Safety
/// Both strings and the renderer's font registry remain live during the comparison.
pub unsafe extern "C" fn xp_app_test_fit_title(
    owner: *const Owner,
    c: &Command,
    text: *const core::ffi::c_char,
    expected: *const core::ffi::c_char,
) -> bool {
    let mut fitted = xp_ui::network::wifi_resources::SmallZ::new();
    fit_title(
        owner,
        c,
        core::ffi::CStr::from_ptr(text).to_bytes(),
        &mut fitted,
    ) && fitted.as_bytes() == core::ffi::CStr::from_ptr(expected).to_bytes()
}
