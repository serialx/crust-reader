//! Live toolbar options. Frozen dialogs and list presentations have their own owners.
use super::EpubSession;
use crate::app::{
    abi::{Resources, Text},
    text_fit::{Fit, MAX_LINE_BYTES},
};
use core::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};
use xp_ui::scene::{Command, Kind, Rect};

#[repr(C)]
pub(crate) struct Options {
    begin: unsafe extern "C" fn(*mut c_void, i16, *mut Text, *mut Rect) -> i32,
    window: unsafe extern "C" fn(*mut c_void, Rect, i32, *mut i32) -> i32,
    row: unsafe extern "C" fn(*mut c_void, Rect, i32, bool, *mut u8) -> Text,
    publish: unsafe extern "C" fn(*mut c_void),
}

impl EpubSession {
    pub(super) fn paint_popup_content(&self, popup: NonNull<c_void>) {
        // Historical lifecycle fixtures supply a fake popup and observe render calls.
        #[cfg(feature = "app-test")]
        unsafe {
            (self.leaves.popup_paint)(popup.as_ptr())
        };
        #[cfg(not(feature = "app-test"))]
        unsafe {
            extern "C" {
                static XP_EPUB_OPTIONS: Options;
            }
            compose(self.resources, popup.as_ptr(), &XP_EPUB_OPTIONS);
        }
    }
}

// Each shape borrows just the current strip. Release it before the next font call.
#[inline(never)]
unsafe fn shape(rect: Rect, paint: u8, radius: u8, width: u8) {
    let cmd = Command {
        kind: if width == 0 { Kind::Fill } else { Kind::Stroke } as u8,
        rect,
        paint,
        radius,
        width,
        corners: 15,
        ..Command::default()
    };
    let mut target = MaybeUninit::uninit();
    let cache = crate::page_render::direct::xp_native_render_target(
        target.as_mut_ptr(),
        core::ptr::null_mut(),
    ) != 0;
    let target = target.assume_init_ref();
    let g = &target.glyphs;
    #[cfg(all(feature = "display-uc8253", target_os = "none"))]
    if let Some(plan) = (crate::app::text_paint::XP_APP_TEXT_FACTS.plan)(target.native)
        .cast::<crate::ui_plan::Plan>()
        .as_mut()
    {
        crate::ui_plan::xp_ui_plan_shape(plan, &cmd, g.clip, g.orientation);
        return;
    }
    if g.buffer.is_null()
        || (cfg!(feature = "band-only") && g.strip == 0)
        || (cache && crate::font_runtime::scanning(target.fonts) != 0)
    {
        return;
    }
    let bytes = core::slice::from_raw_parts_mut(g.buffer, g.buffer_len as usize);
    if let Some(mut strip) = xp_core::strip::Strip::new(core::ptr::read(g), bytes) {
        xp_ui::draw::geometry(&mut strip, &cmd);
    }
}

// The SDK centers each wrapped title line by its advance, even a lone digit.
// A partial line needs a terminator for prepared-label consumers.
#[inline(never)]
unsafe fn caption(services: &Resources, screen: Rect, cmd: &mut Command, title: Text) {
    let fit = Fit {
        services,
        font: cmd.font,
        bold: true,
        width: cmd.rect.w.into(),
    };
    let mut rest = title.bytes().unwrap_or_default();
    let left = cmd.rect.x;
    let mut buffer = [0u8; MAX_LINE_BYTES + 4];
    for last in [false, true] {
        let Some((line, next)) = fit.box_line(rest) else {
            break;
        };
        let mut n = line.len();
        buffer[..n].copy_from_slice(line);
        if last && !next.is_empty() {
            loop {
                buffer[n..n + 3].copy_from_slice("…".as_bytes());
                if n == 0 || fit.measure(&buffer[..n + 3]) as i16 <= cmd.rect.w {
                    n += 3;
                    break;
                }
                n -= 1;
                while n > 0 && buffer[n] & 0xc0 == 0x80 {
                    n -= 1;
                }
            }
        }
        buffer[n] = 0;
        let width = fit.measure(&buffer[..n]) as i16;
        if width > 0 {
            cmd.rect.x = left + (cmd.rect.w - width).max(0) / 2;
            services.draw_text(cmd, screen, Text::from_terminated(&buffer[..=n]));
        }
        cmd.rect.y += cmd.rect.h;
        rest = next;
    }
}

// Only menu_more and settings populate this overlay, with a caption and no body.
// The render lock protects the widget, renderer and all terminated text loans.
#[inline(never)]
unsafe fn compose(services: &Resources, popup: *mut c_void, options: &Options) {
    let mut facts = MaybeUninit::uninit();
    (services.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
    let facts = facts.assume_init_ref();
    let l = &facts.metrics;
    let font = l.body_font;
    let line = services.line_height(font) as i16;
    let mut title = MaybeUninit::uninit();
    let mut safe = Rect::default();
    let count = (options.begin)(popup, line, title.as_mut_ptr(), &mut safe);
    if count <= 0 {
        return;
    }
    let title = title.assume_init();
    let pad = l.popup_padding;
    let gap = l.popup_gap;
    let margin = l.popup_side_margin;
    let w = (safe.w * 3 / 4).min(safe.w - margin * 2);
    let inner = w - pad * 2;
    let caption_height = if title.len == 0 {
        0
    } else {
        services.wrapped_height(title, font, inner, 1, 2) + gap
    };
    let step = line + 2 * l.selection_padding + gap;
    let base = 2 * pad + caption_height;
    let visible = i32::from((safe.h - 2 * margin - base) / step).clamp(1, count.min(16));
    let h = base + visible as i16 * step;
    let card = Rect {
        x: safe.x + (safe.w - w) / 2,
        y: safe.y + (safe.h - h) / 2,
        w,
        h,
    };
    let mut selected = 0;
    let first = (options.window)(popup, card, visible, &mut selected);
    shape(card, 1, l.popup_radius, 0);
    if l.popup_border != 0 {
        shape(card, 0, l.popup_radius, l.popup_border);
    }
    let screen = Rect {
        w: facts.width,
        h: facts.height,
        ..Rect::default()
    };
    let mut cmd = Command {
        rect: Rect {
            x: card.x + pad,
            y: card.y + pad,
            w: inner,
            h: line,
        },
        font,
        kind: Kind::Text as u8,
        style: 1,
        ..Command::default()
    };
    if title.len != 0 {
        caption(services, screen, &mut cmd, title);
    }
    let radius = if l.selection == 0 { l.row_radius } else { 0 };
    let mut row = Rect {
        y: card.y + pad + caption_height + gap,
        h: step - gap,
        x: card.x + pad,
        w: inner,
    };
    let top = row.y;
    cmd.style = 0;
    cmd.align = 1;
    cmd.max_lines = 1;
    for index in first..first + visible {
        let mut state = 0;
        let label = (options.row)(popup, row, index, index == selected, &mut state);
        let inverted = state == 2 || (state == 1 && radius > 0);
        let fill = if inverted {
            0
        } else if state == 1 {
            2
        } else {
            1
        };
        shape(row, fill, radius, 0);
        cmd.paint = u8::from(inverted);
        cmd.rect = Rect {
            x: row.x + 4,
            y: row.y + 2,
            w: row.w - 8,
            h: row.h - 4,
        };
        services.draw_text(&cmd, screen, label);
        row.y += step;
    }
    if visible < count {
        let track = Rect {
            x: card.x + w - pad / 2 - 2,
            y: top,
            w: 4,
            h: visible as i16 * step - gap,
        };
        let height = i32::from(track.h);
        let thumb = (height * visible / count).max(4);
        let offset = (height - thumb) * first / (count - visible);
        shape(track, 2, 0, 0);
        shape(
            Rect {
                y: top + offset as i16,
                h: thumb as i16,
                ..track
            },
            0,
            0,
            0,
        );
    }
    (options.publish)(popup);
}

#[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
#[no_mangle]
/// # Safety
/// The fixture supplies a live renderer, widget and callbacks for this call only.
pub(crate) unsafe extern "C" fn xp_epub_test_options(
    services: &Resources,
    popup: *mut c_void,
    options: &Options,
) {
    compose(services, popup, options);
}
