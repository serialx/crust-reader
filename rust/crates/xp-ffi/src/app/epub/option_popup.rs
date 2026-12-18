//! Live toolbar options and the reader load-failure dialog on a white page.
use super::EpubSession;
use crate::app::{
    abi::{Resources, Text},
    text_fit::{Fit, Measure, MAX_LINE_BYTES},
};
use core::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};
use xp_ui::scene::{Command, Kind, Rect};

#[repr(C)]
struct Source {
    live: *mut c_void,
    saved: *const c_void,
    selection: i32,
}

#[cfg(not(feature = "app-test"))]
extern "C" {
    static XP_EPUB_OPTIONS: Options;
}

#[repr(C)]
pub(crate) struct Options {
    begin: unsafe extern "C" fn(*const Source, i16, *mut Text, *mut Rect) -> i32,
    window: unsafe extern "C" fn(*const Source, Rect, i32, *mut i32) -> i32,
    row: unsafe extern "C" fn(*const Source, Rect, i32, bool, *mut u8) -> Text,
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
            compose(
                self.resources,
                &Source {
                    live: popup.as_ptr(),
                    saved: core::ptr::null(),
                    selection: -1,
                },
                &XP_EPUB_OPTIONS,
            );
        }
    }
}

#[inline(never)]
unsafe fn shape(rect: Rect, paint: u8, radius: u8, width: u8) {
    crate::app::scene::shape(&Command {
        kind: if width == 0 { Kind::Fill } else { Kind::Stroke } as u8,
        rect,
        paint,
        radius,
        width,
        corners: 15,
        ..Command::default()
    });
}

// The SDK centers each wrapped title line by its advance, even a lone digit.
// A partial line needs a terminator for prepared-label consumers.
#[inline(never)]
unsafe fn caption(services: &Resources, screen: Rect, cmd: &mut Command, title: Text) {
    let fit = Fit {
        services: Measure::Resources(services),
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

// Toolbar options have only a caption. Load failures have only a message and a frozen selection.
// The render lock protects the widget, renderer and all terminated text loans.
#[inline(never)]
unsafe fn compose(services: &Resources, source: &Source, options: &Options) -> bool {
    let frozen = source.selection >= 0;
    let mut facts = MaybeUninit::uninit();
    (services.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
    let facts = facts.assume_init_ref();
    let l = &facts.metrics;
    let font = l.body_font;
    let line = services.line_height(font) as i16;
    let mut title = MaybeUninit::uninit();
    let mut safe = Rect::default();
    let count = (options.begin)(source, line, title.as_mut_ptr(), &mut safe);
    if count <= 0 {
        return false;
    }
    let title = title.assume_init();
    let pad = l.popup_padding;
    let gap = l.popup_gap;
    let margin = l.popup_side_margin;
    let w = (safe.w * 3 / 4).min(safe.w - margin * 2);
    let inner = w - pad * 2;
    let caption_height = if title.len == 0 {
        0
    } else if frozen {
        services.wrapped_height(title, font, inner, 0, 6)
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
    let mut selected = source.selection;
    let first = (options.window)(source, card, visible, &mut selected);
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
    if frozen {
        // The SDK measures the box with layoutText, then delegates the message
        // to the renderer's centered wrap, including ink centering for digits.
        cmd.style = 0;
        cmd.align = 1;
        cmd.max_lines = 6;
        cmd.rect.h = caption_height;
        services.draw_text(&cmd, screen, title);
    } else if title.len != 0 {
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
        let label = (options.row)(source, row, index, index == selected, &mut state);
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
    if !frozen {
        (options.publish)(source.live);
    }
    true
}

#[cfg(all(feature = "app-test", feature = "sd-font-catalog"))]
#[no_mangle]
/// # Safety
/// The fixture supplies a live renderer, widget and callbacks for this call only.
pub(crate) unsafe extern "C" fn xp_epub_test_options(
    services: &Resources,
    popup: *mut c_void,
    options: &Options,
    failure: bool,
) {
    compose(
        services,
        &Source {
            live: popup,
            saved: core::ptr::null(),
            selection: if failure { 2 } else { -1 },
        },
        options,
    );
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test"),
    not(feature = "reader-strips")
))]
mod white {
    extern crate alloc;

    use super::*;
    use crate::{
        app::epub::band_geometry::BandGeometry,
        font_runtime::screen::PixelCheck,
        ui_plan::{files, xp_ui_plan_create, xp_ui_plan_ready, Plan},
    };
    use alloc::boxed::Box;
    use core::{ptr, sync::atomic::Ordering};
    use xp_core::i18n::ids;

    extern "C" {
        fn xp_native_dictionary_record_begin(storage: *mut usize, plan: *mut c_void);
        fn xp_native_dictionary_record_end(storage: *mut usize);
    }

    /// # Safety
    /// The render lock protects exactly one live or saved source and its terminated
    /// labels for this call. Only the returned plan transfers to the native frame.
    #[no_mangle]
    unsafe extern "C" fn xp_epub_white_option_plan(
        live: *mut c_void,
        saved: *const c_void,
        selection: i32,
        budget: usize,
        captured: &mut u32,
        sd: bool,
    ) -> *mut Plan {
        let Some(app) = crate::app::app() else {
            return ptr::null_mut();
        };
        let g = BandGeometry::current();
        let raw = xp_ui_plan_create(g.width as u16, g.height as u16, budget);
        if raw.is_null() {
            return ptr::null_mut();
        }
        let mut plan = Box::from_raw(raw);
        let source = Source {
            live,
            saved,
            selection,
        };
        let fonts = app
            .resources
            .font_owner
            .get()
            .cast::<crate::font_registry::Owner>();
        let generation = &*(*fonts).registry.generation;
        let pin = if sd {
            if !files::xp_font_files_begin(fonts) {
                return ptr::null_mut();
            }
            None
        } else if let Some(pin) = PixelCheck::begin(fonts) {
            Some(pin)
        } else {
            return ptr::null_mut();
        };
        let scanned = generation.load(Ordering::Acquire);
        let mut scope = MaybeUninit::<[usize; 4]>::uninit();
        xp_native_dictionary_record_begin(
            scope.as_mut_ptr().cast(),
            ptr::from_mut(&mut *plan).cast(),
        );
        app.resources.draw_footer(
            &[
                ids::STR_BACK,
                ids::STR_SELECT,
                ids::STR_DIR_UP,
                ids::STR_DIR_DOWN,
            ]
            .map(|id| app.resources.translate_terminated(id)),
        );
        let painted = compose(app.resources, &source, &XP_EPUB_OPTIONS);
        xp_native_dictionary_record_end(scope.as_mut_ptr().cast());
        if let Some(pin) = pin {
            if pin.finish().is_none() || !painted || scanned != generation.load(Ordering::Acquire) {
                return ptr::null_mut();
            }
        } else {
            // There is no list under the dialog. Bind the recorded glyphs and
            // kerning only while the frame still has its original font table.
            let mut degraded = false;
            let ready = painted
                && scanned == *captured
                && scanned == generation.load(Ordering::Acquire)
                && files::bind(fonts, &mut plan, false, &mut degraded);
            files::xp_font_files_cancel(fonts);
            if !ready {
                return ptr::null_mut();
            }
            if degraded {
                (app.epub.log)(
                    1,
                    Text::from_bytes(b"FBF"),
                    Text::from_bytes(b"Popup used built-in glyphs for unavailable SD characters"),
                );
            }
            *captured = generation.load(Ordering::Acquire);
        }
        if xp_ui_plan_ready(&plan) {
            Box::into_raw(plan)
        } else {
            ptr::null_mut()
        }
    }
}
