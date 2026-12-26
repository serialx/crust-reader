//! Live toolbar options and the reader load-failure dialog on a white page.
use super::EpubSession;
use crate::app::{
    abi::{Resources, Text},
    text_fit::{Fit, Measure, MAX_LINE_BYTES},
};
use core::{ffi::c_void, mem::MaybeUninit, ptr::NonNull};
use xp_ui::scene::{Command, Kind, Rect};

// Negative selections follow the live widget. A committed dialog on white or
// over a page carries the nonnegative selection that was actually displayed.
const LIVE_TITLE: i16 = -1;
#[cfg(not(all(feature = "band-only", target_os = "none", not(feature = "app-test"))))]
const LIVE_MESSAGE: i16 = -2;

#[repr(C)]
struct Source {
    live: *mut c_void,
    saved: *const c_void,
    selection: i16,
    /// Draw the bold title. Otherwise the body is a centered message.
    title: bool,
}

/// The widget or its copy, for the painters. Only a widget registers touch areas.
impl Source {
    #[cfg(all(
        feature = "display-uc8253",
        feature = "band-only",
        target_os = "none",
        not(feature = "app-test")
    ))]
    unsafe fn copy(&self) -> Option<&saved::Dialog> {
        self.saved.cast::<saved::Dialog>().as_ref()
    }
    unsafe fn begin(
        &self,
        options: &Options,
        line: i16,
        title: &mut MaybeUninit<Text>,
        safe: &mut Rect,
    ) -> i32 {
        let count = (options.begin)(self, line, title.as_mut_ptr(), safe);
        #[cfg(all(
            feature = "display-uc8253",
            feature = "band-only",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if let Some(copy) = self.copy() {
            title.write(copy.title(self.title));
            return copy.count;
        }
        count
    }
    unsafe fn window(
        &self,
        options: &Options,
        card: Rect,
        visible: i32,
        selected: &mut i32,
    ) -> i32 {
        #[cfg(all(
            feature = "display-uc8253",
            feature = "band-only",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if let Some(copy) = self.copy() {
            return copy.first;
        }
        #[cfg(not(feature = "app-test"))]
        let selected = {
            // SAFETY: begin accepted the live widget under the render lock. A
            // saved dialog returned above. Read selection once for this paint.
            let current = xp_reader_popup_index(self.live);
            if self.selection < 0 {
                *selected = current;
            }
            // Replaying an older selection must not scroll the live widget.
            if *selected == current {
                selected as *mut i32
            } else {
                core::ptr::null_mut()
            }
        };
        (options.window)(self, card, visible, selected)
    }
    unsafe fn row(
        &self,
        options: &Options,
        row: Rect,
        index: i32,
        selected: bool,
        state: &mut u8,
    ) -> Text {
        #[cfg(all(
            feature = "display-uc8253",
            feature = "band-only",
            target_os = "none",
            not(feature = "app-test")
        ))]
        if let Some(copy) = self.copy() {
            *state = selected.into();
            return copy.row(index);
        }
        (options.row)(self, row, index, selected, state)
    }
}

#[cfg(not(feature = "app-test"))]
extern "C" {
    static XP_EPUB_OPTIONS: Options;
    fn xp_reader_popup_index(popup: *const c_void) -> i32;
}

#[repr(C)]
pub(crate) struct Options {
    begin: unsafe extern "C" fn(*const Source, i16, *mut Text, *mut Rect) -> i32,
    window: unsafe extern "C" fn(*const Source, Rect, i32, *mut i32) -> i32,
    row: unsafe extern "C" fn(*const Source, Rect, i32, bool, *mut u8) -> Text,
    publish: unsafe extern "C" fn(*mut c_void),
    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "app-test")
    ))]
    rows: Rows,
}

impl EpubSession {
    pub(super) fn paint_popup_content(&self, popup: NonNull<c_void>) {
        self.paint_interactive(popup, LIVE_TITLE);
    }

    fn paint_interactive(&self, popup: NonNull<c_void>, _selection: i16) {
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
                    selection: _selection,
                    title: _selection == LIVE_TITLE,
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

// Toolbar and list options have a title. Load failures have a centered message.
// The render lock protects the widget, renderer and all terminated text loans.
#[inline(never)]
unsafe fn compose(services: &Resources, source: &Source, options: &Options) -> bool {
    let message = !source.title;
    let mut facts = MaybeUninit::uninit();
    (services.theme_snapshot)(core::ptr::null_mut(), facts.as_mut_ptr());
    let facts = facts.assume_init_ref();
    let l = &facts.metrics;
    let font = l.body_font;
    let line = services.line_height(font) as i16;
    let mut title = MaybeUninit::uninit();
    let mut safe = Rect::default();
    let count = source.begin(options, line, &mut title, &mut safe);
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
    } else if message {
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
    let mut selected = source.selection.into();
    let first = source.window(options, card, visible, &mut selected);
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
    if message {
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
        let label = source.row(options, row, index, index == selected, &mut state);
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
    if source.selection < 0 {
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
            title: !failure,
        },
        options,
    );
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
#[repr(C)]
struct Rows {
    source: unsafe extern "C" fn() -> *const c_void,
    unprepared: unsafe extern "C" fn(*mut c_void, *mut i32) -> u32,
    label: unsafe extern "C" fn(*const c_void, u32) -> *const u8,
    selection: unsafe extern "C" fn(*mut c_void) -> i32,
    ui_font: i32,
    #[cfg(feature = "band-only")]
    white: white::Access,
}

/// The toolbar reads its dialog through the same table under the render lock.
#[cfg(all(
    feature = "display-uc8253",
    not(feature = "reader-strips"),
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod dialog {
    use super::{c_void, XP_EPUB_OPTIONS};

    pub(in crate::app::epub) fn ui_font() -> i32 {
        unsafe { XP_EPUB_OPTIONS.rows.ui_font }
    }
    pub(in crate::app::epub) unsafe fn selection(dialog: *mut c_void) -> i32 {
        (XP_EPUB_OPTIONS.rows.selection)(dialog)
    }
    /// Let touch input use the hit table of the dialog that was just recorded.
    pub(in crate::app::epub) unsafe fn publish(dialog: *mut c_void) {
        (XP_EPUB_OPTIONS.publish)(dialog);
    }
}

#[cfg(not(feature = "app-test"))]
unsafe fn hints(resources: &Resources) {
    use xp_core::i18n::ids;
    resources.draw_footer(
        &[
            ids::STR_BACK,
            ids::STR_SELECT,
            ids::STR_DIR_UP,
            ids::STR_DIR_DOWN,
        ]
        .map(|id| resources.translate_terminated(id)),
    );
}

impl EpubSession {
    pub(super) fn present_plain_popup(&self, popup: NonNull<c_void>) {
        self.present_buffered(popup, LIVE_TITLE);
    }

    pub(super) fn present_failure(
        &self,
        popup: NonNull<c_void>,
        access: &super::ResourceAccess<'_>,
    ) {
        #[cfg(all(feature = "band-only", target_os = "none", not(feature = "app-test")))]
        {
            let _ = access;
            // A refused plan or installation keeps the previous picture.
            unsafe {
                white::present(popup.as_ptr());
            }
        }
        #[cfg(not(all(feature = "band-only", target_os = "none", not(feature = "app-test"))))]
        {
            self.render_operation(access, xp_ui::reader::render::Command::Clear(255));
            self.present_buffered(popup, LIVE_MESSAGE);
        }
    }

    fn present_buffered(&self, popup: NonNull<c_void>, selection: i16) {
        if cfg!(all(
            feature = "band-only",
            target_os = "none",
            not(feature = "app-test")
        )) {
            return;
        }
        #[cfg(not(feature = "app-test"))]
        unsafe {
            hints(self.resources);
        }
        self.paint_interactive(popup, selection);
        #[cfg(not(feature = "app-test"))]
        unsafe {
            (self.resources.refresh)(xp_ui::scene::Refresh::Fast as u8);
        }
    }

    #[cfg(all(
        feature = "display-uc8253",
        target_os = "none",
        not(feature = "simple-band-compare")
    ))]
    pub(super) unsafe fn present_list_popup(
        &self,
        handle: NonNull<c_void>,
        slot: *const c_void,
    ) -> bool {
        let rows = &XP_EPUB_OPTIONS.rows;
        if (rows.source)() != slot {
            return false;
        }
        #[cfg(not(feature = "band-only"))]
        if {
            use super::render_resources::physical::{Physical, Query};
            self.leaves.query(Query::UsesBandPath) == 0
        } {
            self.present_plain_popup(handle);
            return true;
        }
        if (self.leaves.popup_active)(handle.as_ptr()) == 0 {
            return false;
        }
        let popup = handle.as_ptr();
        let mut font = 0;
        let count = (rows.unprepared)(popup, &mut font);
        if count != 0 {
            prewarm(self.resources, popup, font, count);
        }
        if !rows::submit(slot, popup) {
            self.present_plain_popup(handle);
        }
        true
    }
}

#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(in crate::app) unsafe fn current_source() -> *const c_void {
    (XP_EPUB_OPTIONS.rows.source)()
}
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
pub(in crate::app) unsafe fn file_options(slot: *const c_void, popup: *mut c_void) -> bool {
    let rows = &XP_EPUB_OPTIONS.rows;
    let mut font = 0;
    let count = (rows.unprepared)(popup, &mut font);
    if count != 0 {
        prewarm(crate::app::app().unwrap().resources, popup, font, count);
    }
    slot == current_source() && rows::submit(slot, popup)
}

// Match the SDK's separate bold caption and regular row batches. Prewarm
// before rebuilding the list, whose prepared plan borrows resident glyphs.
#[cfg(all(feature = "display-uc8253", target_os = "none"))]
unsafe fn prewarm(resources: &Resources, popup: *mut c_void, font: i32, count: u32) {
    let owner = resources
        .font_owner
        .get()
        .cast::<crate::font_registry::Owner>();
    if (*owner).registry.fallback(font) == 0 {
        return;
    }
    let provider = crate::font_registry::xp_font_registry_provider(owner.cast());
    struct Batch {
        popup: *mut c_void,
        count: u32,
        caption: bool,
    }
    unsafe extern "C" fn label(raw: *const c_void, i: u32) -> *const u8 {
        let b = &*raw.cast::<Batch>();
        if i == b.count {
            return c"…".as_ptr().cast();
        }
        (XP_EPUB_OPTIONS.rows.label)(b.popup, if b.caption { u32::MAX } else { i })
    }
    for caption in [true, false] {
        let b = Batch {
            popup,
            count: if caption { 1 } else { count },
            caption,
        };
        let raw = core::ptr::from_ref(&b).cast();
        for i in 0..b.count {
            let s = label(raw, i);
            if s.is_null() || *s == 0 {
                continue;
            }
            let len = core::ffi::CStr::from_ptr(s.cast()).to_bytes().len();
            let id = crate::textm::xp_native_resolve(&provider, font, s, len, caption as u8);
            if id == font {
                continue;
            }
            if crate::font_sd::control(owner).face(id).is_some() {
                crate::font_sd::xp_sd_font_prewarm(
                    owner,
                    id,
                    label,
                    raw,
                    b.count + u32::from(!caption),
                    1 << u8::from(caption),
                    0,
                    0,
                    1,
                );
            }
            break;
        }
    }
}

#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(feature = "app-test")
))]
pub(super) mod page;
#[cfg(all(
    feature = "display-uc8253",
    target_os = "none",
    not(feature = "app-test")
))]
mod rows;
#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(feature = "app-test")
))]
pub(in crate::app) mod white;

#[cfg(not(feature = "app-test"))]
pub(super) mod text_settings;
#[cfg(not(feature = "app-test"))]
pub(in crate::app) use text_settings::popup;

#[cfg(all(target_os = "none", not(feature = "app-test")))]
pub(super) mod selection;

#[cfg(not(any(feature = "band-only", feature = "app-test")))]
pub(in crate::app) unsafe fn file_plain(popup: *mut c_void) -> bool {
    let services = crate::app::app().unwrap().resources;
    hints(services);
    compose(
        services,
        &Source {
            live: popup,
            saved: core::ptr::null(),
            selection: LIVE_TITLE,
            title: true,
        },
        &XP_EPUB_OPTIONS,
    );
    (services.refresh)(xp_ui::scene::Refresh::Fast as u8);
    true
}

// Only the popup layers of app/scene/list use these. No screen has them yet.
#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(feature = "app-test")
))]
#[allow(dead_code)]
pub(in crate::app) mod layer;
#[cfg(all(
    feature = "display-uc8253",
    feature = "band-only",
    target_os = "none",
    not(feature = "app-test")
))]
#[allow(dead_code)]
mod saved;
