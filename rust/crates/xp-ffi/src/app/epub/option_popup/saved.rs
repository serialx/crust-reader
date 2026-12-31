//! The option dialog above a recorded screen, and the copy of a widget that its
//! picture can outlive. The copy keeps the caption, the subject, the body and the
//! visible rows. The render lock protects the widget.
use super::{shape, Source, XP_EPUB_OPTIONS};
use crate::app::{
    abi::{Resources, Text, MEMORY_DEFAULT},
    text_fit::{Fit, Measure, MAX_LINE_BYTES},
};
use core::{
    ffi::{c_void, CStr},
    mem::MaybeUninit,
    ptr,
};
use xp_ui::scene::{Command, Kind, Rect};

const ROWS: usize = 16;
const ELLIPSIS: &[u8] = "…".as_bytes();

/// The texts of a widget from the first visible row on.
#[repr(C)]
pub(super) struct Dialog {
    /// The block of all texts. `layer::Copy` frees it, then the copy.
    storage: *mut c_void,
    /// Caption, subject and body, then the rows from `first` on. Null draws nothing.
    texts: [*const u8; 3 + ROWS],
    pub(super) first: i32,
    pub(super) count: i32,
}
#[cfg(target_pointer_width = "32")]
const _: () = assert!(size_of::<Dialog>() == 88);

impl Dialog {
    fn label(&self, slot: usize) -> Text {
        let raw = self.texts.get(slot).copied().unwrap_or(ptr::null());
        // SAFETY: xp_option_copy publishes only nulls or terminated strings in
        // this dialog's storage. The owner keeps it alive until release.
        unsafe { text(raw) }.unwrap_or(Text::from_bytes(b""))
    }

    /// The caption or the body, as the simple dialogs draw them.
    pub(super) fn title(&self, caption: bool) -> Text {
        self.label(if caption { 0 } else { 2 })
    }

    pub(super) fn row(&self, index: i32) -> Text {
        let offset = index.wrapping_sub(self.first) as usize;
        self.label(offset.saturating_add(3))
    }
}

unsafe fn text(raw: *const u8) -> Option<Text> {
    (!raw.is_null()).then(|| Text::from_bytes(CStr::from_ptr(raw.cast()).to_bytes()))
}

/// A widget numbers its texts: the caption, then the subject, the body and the rows.
const CAPTION: u32 = u32::MAX;
unsafe fn borrowed(widget: *const c_void, index: u32) -> *const u8 {
    (XP_EPUB_OPTIONS.rows.label)(widget, index)
}

/// Copy the shown window of a widget. Null means that one of the two blocks was refused.
#[no_mangle]
pub(super) unsafe extern "C" fn xp_option_copy(widget: *const c_void) -> *mut Dialog {
    let services = crate::app::app().unwrap().resources;
    let allocate = |bytes| (services.buffer_allocate)(MEMORY_DEFAULT, bytes);
    let copy = allocate(size_of::<Dialog>()).cast::<Dialog>();
    if copy.is_null() {
        return copy;
    }
    let mut first = 0;
    let count = (XP_EPUB_OPTIONS.rows.white.window)(widget, &mut first);
    copy.write(Dialog {
        storage: ptr::null_mut(),
        texts: [ptr::null(); 3 + ROWS],
        first,
        count,
    });
    let texts = &mut (*copy).texts;
    let shown = 3 + (count - first).clamp(0, ROWS as i32) as usize;
    let mut bytes = 0;
    for (i, to) in texts[..shown].iter_mut().enumerate() {
        *to = borrowed(
            widget,
            match i {
                0 => CAPTION,
                1 | 2 => i as u32 - 1,
                _ => (first + i as i32) as u32 - 1,
            },
        );
        if !to.is_null() {
            bytes += CStr::from_ptr(to.cast()).to_bytes_with_nul().len();
        }
    }
    let mut at = allocate(bytes);
    if at.is_null() {
        release(copy);
        return ptr::null_mut();
    }
    (*copy).storage = at.cast();
    for to in texts.iter_mut().filter(|to| !to.is_null()) {
        let n = CStr::from_ptr(to.cast()).to_bytes_with_nul().len();
        ptr::copy_nonoverlapping(*to, at, n);
        *to = at;
        at = at.add(n);
    }
    copy
}
/// Free a copy that Rust owns.
pub(super) unsafe fn release(copy: *mut Dialog) {
    let services = crate::app::app().unwrap().resources;
    if !(*copy).storage.is_null() {
        (services.buffer_release)(MEMORY_DEFAULT, (*copy).storage.cast());
    }
    (services.buffer_release)(MEMORY_DEFAULT, copy.cast());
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

/// Paint the widget or its copy with the selection of `source`. `safe` is the area
/// that the button hints leave free. A widget also gets its touch areas, which wait
/// for `publish`. False means that the copy holds no such window.
#[inline(never)]
pub(super) unsafe fn paint(services: &Resources, source: &Source, safe: Rect, count: i32) -> bool {
    if count <= 0 {
        return false;
    }
    let mut facts = MaybeUninit::uninit();
    (services.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
    let facts = facts.assume_init_ref();
    let l = &facts.metrics;
    let font = l.body_font;
    let line = services.line_height(font) as i16;
    let (pad, gap, margin) = (l.popup_padding, l.popup_gap, l.popup_side_margin);
    let w = (safe.w * 3 / 4).min(safe.w - margin * 2);
    let inner = w - pad * 2;
    let [caption, subject, body] = match source.copy() {
        Some(copy) => [copy.texts[0], copy.texts[1], copy.texts[2]],
        None => [CAPTION, 0, 1].map(|i| borrowed(source.live, i)),
    }
    .map(|raw| text(raw));
    let height = |text: Option<Text>, style, limit, gap| {
        text.map_or(0, |text| {
            services.wrapped_height(text, font, inner, style, limit) + gap
        })
    };
    let body_height = height(body, 0, 6, 0);
    let base = 2 * pad + height(caption, 1, 2, gap) + height(subject, 0, 3, gap) + body_height;
    let step = line + 2 * l.selection_padding + gap;
    let visible = i32::from((safe.h - 2 * margin - base) / step).clamp(1, count.min(ROWS as i32));
    let h = base + visible as i16 * step;
    let card = Rect {
        x: safe.x + (safe.w - w) / 2,
        y: safe.y + (safe.h - h) / 2,
        w,
        h,
    };
    let mut selection = source.selection.into();
    let first = source.window(&XP_EPUB_OPTIONS, card, visible, &mut selection);
    if first < 0 || first > count - visible {
        return false;
    }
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
    for index in first..first + visible {
        let mut state = 0;
        let label = source.row(&XP_EPUB_OPTIONS, row, index, index == selection, &mut state);
        let inverted = state == 2 || (state == 1 && radius > 0);
        let fill = match (state, inverted) {
            (_, true) => 0,
            (1, _) => 2,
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
        services.draw_text(&cmd, screen, label);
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
