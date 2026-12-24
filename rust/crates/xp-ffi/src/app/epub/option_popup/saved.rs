//! Copied options above a list. The copy keeps the caption, the subject, the body
//! and the visible rows, so that its picture can outlive the widget.
use super::shape;
use crate::app::{
    abi::{Resources, Text},
    text_fit::{Fit, Measure, MAX_LINE_BYTES},
};
use core::{ffi::c_void, mem::MaybeUninit};
use xp_ui::scene::{Command, Kind, Rect};

const ROWS: usize = 16;
const ELLIPSIS: &[u8] = "…".as_bytes();

/// SavedOptionDialog in OptionPopup.h. OptionPopup.cpp checks the size, and
/// test/replay_ownership/p33 reads the fields of a native copy through this type.
#[repr(C)]
pub(super) struct Dialog {
    /// Caption, subject and body, then the rows from `first` on. Null draws nothing.
    texts: [*const u8; 3 + ROWS],
    first: i32,
    count: usize,
    _storage: *mut c_void,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Dialog>() == 88);

unsafe fn text(raw: *const u8) -> Option<Text> {
    (!raw.is_null()).then(|| Text::from_bytes(core::ffi::CStr::from_ptr(raw.cast()).to_bytes()))
}

/// Draw at most `limit` centered lines from the top of the command. Each line is a
/// run of its own at its measured place, as the SDK lays them out.
#[inline(never)]
unsafe fn lines(services: &Resources, screen: Rect, cmd: &mut Command, text: Text, limit: u8) {
    let fit = Fit {
        services: Measure::Resources(services),
        font: cmd.font,
        bold: cmd.style != 0,
        width: cmd.rect.w.into(),
    };
    let mut rest = text.bytes().unwrap_or_default();
    let left = cmd.rect.x;
    // Prepared labels need a terminator behind each partial line.
    let mut buffer = [0u8; MAX_LINE_BYTES + 4];
    for index in 1..=limit {
        let Some((line, next)) = fit.box_line(rest) else {
            break;
        };
        let mut n = line.len();
        buffer[..n].copy_from_slice(line);
        if index == limit && !next.is_empty() {
            loop {
                buffer[n..n + 3].copy_from_slice(ELLIPSIS);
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
    cmd.rect.x = left;
}

/// Paint the copy with the selection that its picture had. `safe` is the area that
/// the button hints leave free. False means that the copy holds no such window.
#[inline(never)]
pub(super) unsafe fn paint(
    services: &Resources,
    dialog: &Dialog,
    selection: i32,
    safe: Rect,
) -> bool {
    let mut facts = MaybeUninit::uninit();
    (services.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
    let facts = facts.assume_init_ref();
    let l = &facts.metrics;
    let font = l.body_font;
    let line = services.line_height(font) as i16;
    let (pad, gap, margin) = (l.popup_padding, l.popup_gap, l.popup_side_margin);
    let w = (safe.w * 3 / 4).min(safe.w - margin * 2);
    let inner = w - pad * 2;
    let [caption, subject, body] =
        [dialog.texts[0], dialog.texts[1], dialog.texts[2]].map(|raw| text(raw));
    let height = |text: Option<Text>, style, limit, gap| {
        text.map_or(0, |text| {
            services.wrapped_height(text, font, inner, style, limit) + gap
        })
    };
    let body_height = height(body, 0, 6, 0);
    let base = 2 * pad + height(caption, 1, 2, gap) + height(subject, 0, 3, gap) + body_height;
    let step = line + 2 * l.selection_padding + gap;
    let count = dialog.count as i32;
    if count <= 0 {
        return false;
    }
    let visible = i32::from((safe.h - 2 * margin - base) / step).clamp(1, count.min(ROWS as i32));
    let first = dialog.first;
    if first < 0 || first > count - visible {
        return false;
    }
    let h = base + visible as i16 * step;
    let card = Rect {
        x: safe.x + (safe.w - w) / 2,
        y: safe.y + (safe.h - h) / 2,
        w,
        h,
    };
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
    if let Some(caption) = caption {
        lines(services, screen, &mut cmd, caption, 2);
        cmd.rect.y += gap;
    }
    cmd.style = 0;
    if let Some(subject) = subject {
        lines(services, screen, &mut cmd, subject, 3);
        cmd.rect.y += gap;
    }
    cmd.align = 1;
    if let Some(body) = body {
        cmd.max_lines = 6;
        cmd.rect.h = body_height;
        services.draw_text(&cmd, screen, body);
    }
    let radius = if l.selection == 0 { l.row_radius } else { 0 };
    let mut row = Rect {
        x: card.x + pad,
        y: card.y + h - pad - (visible as i16 * step - gap),
        w: inner,
        h: step - gap,
    };
    let track = Rect {
        x: card.x + w - pad / 2 - 2,
        y: row.y,
        w: 4,
        h: visible as i16 * step - gap,
    };
    cmd.max_lines = 1;
    for (index, &raw) in (first..first + visible).zip(&dialog.texts[3..]) {
        let selected = index == selection;
        let inverted = selected && radius > 0;
        let fill = match (selected, inverted) {
            (_, true) => 0,
            (true, _) => 2,
            _ => 1,
        };
        shape(row, fill, radius, 0);
        cmd.paint = u8::from(inverted);
        cmd.rect = Rect {
            x: row.x + 4,
            y: row.y + 2,
            w: row.w - 8,
            h: row.h - 4,
        };
        if let Some(label) = text(raw) {
            services.draw_text(&cmd, screen, label);
        }
        row.y += step;
    }
    if visible < count {
        let height = i32::from(track.h);
        let thumb = (height * visible / count).max(4);
        let offset = (height - thumb) * first / (count - visible);
        shape(track, 2, 0, 0);
        let thumb = Rect {
            y: track.y + offset as i16,
            h: thumb as i16,
            ..track
        };
        shape(thumb, 0, 0, 0);
    }
    true
}
