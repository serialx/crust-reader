//! Synchronous App text over the renderer's live label pass, recording plan or pixel target.
extern crate alloc;

use super::{abi, resources::Text, text_fit::Fit};
use crate::{
    font_registry::Owner,
    page_render::direct::{xp_native_render_target, Target},
    text_run::Run,
};
use alloc::vec::Vec;
use core::{ffi::c_void, mem::MaybeUninit};
use xp_ui::scene::{Command, Rect};

#[cfg(all(feature = "display-uc8253", target_os = "none"))]
#[repr(C)]
pub(crate) struct Facts {
    prepared: unsafe extern "C" fn(*mut c_void) -> bool,
    pub(super) plan: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    pub(crate) flash: unsafe extern "C" fn(*const u8) -> bool,
}
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
extern "C" {
    pub(crate) static XP_APP_TEXT_FACTS: Facts;
}

// The caller holds the render lock and lends a terminated label through the last glyph.
#[inline(never)]
pub(super) unsafe fn paint(services: &abi::Resources, c: &Command, clip: Rect, text: abi::Text) {
    let mut target = MaybeUninit::uninit();
    let mut scene = MaybeUninit::uninit();
    let cache = xp_native_render_target(target.as_mut_ptr(), scene.as_mut_ptr()) != 0;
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
    let (bytes, label) = if !plan.is_null()
        && c.kind == xp_ui::scene::Kind::TextHandle as u8
        && c.max_lines == 1
        && c.style <= 1
        && c.rect.w > 0
        && !bytes.is_empty()
        && crate::font_sd::control(target.fonts).face(c.font).is_some()
        && fit_title(target.fonts, c, bytes, &mut fitted)
    {
        (fitted.as_bytes(), fitted.as_z().as_ptr())
    } else {
        (bytes, text.data)
    };
    // Only the active prepared sequence may consume a label, including an empty one.
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    if (XP_APP_TEXT_FACTS.prepared)(target.native) {
        let paint = scene.assume_init_ref();
        let line = if bytes.is_empty() {
            c"".as_ptr()
        } else {
            label.cast()
        };
        (paint.text.unwrap())(paint.context, &target.glyphs, c, clip, line);
        return;
    }
    if bytes.is_empty() {
        return;
    }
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
    if cache {
        target.glyphs.scanning = crate::font_runtime::scanning(target.fonts);
    }
    draw(services, c, bytes, target, cache, plan);
}

// Keep the font engine and wrapping scratch off the prepared replay stack.
#[inline(never)]
pub(super) unsafe fn draw(
    services: &abi::Resources,
    c: &Command,
    bytes: &[u8],
    target: &Target,
    cache: bool,
    plan: *mut c_void,
) {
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
    // The native guide centers by ascender with two pixels between lines.
    let hint = c.kind == xp_ui::scene::Kind::HintText as u8;
    let (width, height) = if hint {
        let ascender = Owner::data(target.fonts, c.font, 0)
            .as_ref()
            .map_or(0, |data| data.ascender);
        (i32::from(r.w) - 8, ascender + 2)
    } else {
        (i32::from(r.w), run.height(c.font))
    };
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
            services,
            font: c.font,
            width,
            bold: style != 0,
        };
        let Ok(n) = fit.wrap(bytes, &mut lines) else {
            return;
        };
        n
    };
    let slack_y = i32::from(r.h) - count as i32 * height;
    let mut y = i32::from(r.y)
        + if hint {
            ((slack_y + 2) / 2).max(1)
        } else {
            (slack_y / 2).max(0)
        };
    for i in 0..count {
        let line = lines.get(i).map_or(bytes, Text::bytes);
        let mut x = i32::from(r.x);
        let mut top = y;
        if hint {
            x += (i32::from(r.w) - 1 - run.width(c.font, line)) / 2;
        } else if c.align != 0 {
            let slack = (i32::from(r.w) - run.width_styled(c.font, line, style)).max(0);
            x += if c.align == 1 { slack / 2 } else { slack };
        }
        if c.align == 1 && line.len() == 1 && line[0].is_ascii_digit() {
            if let Some(origin) = digit(target.fonts, c, line[0]) {
                (x, top) = origin;
            }
        }
        run.paint_styled(c.font, x, top, line, style, c.paint != 1, plan);
        y += height;
    }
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
    services: &abi::Resources,
    c: &Command,
    clip: Rect,
    text: abi::Text,
) {
    paint(services, c, clip, text);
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
