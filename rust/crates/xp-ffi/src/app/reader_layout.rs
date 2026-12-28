// SAFETY(unsafe_code): Startup borrows static labels. Measurements return only scalar values.
//! Sample the installed theme and renderer at the point of use. Only KOReader
//! publishes shared tokens. Its reservation call publishes without measuring.
use super::theme_tokens::refresh;
use xp_ui::{network::style_list, theme::Theme};

// UIScale.h and BuiltinFontIds.h select the same fixed tier on every board.
const SMALL: i32 = -1769521860;
const UI_10: i32 = 1322569422;
const UI_12: i32 = 1831230762;
fn scale() -> (i32, i32) {
    (UI_10, UI_12)
}
use xp_ui::{boot::view, dictionary::selection, home::file_view, koreader, scene::Rect, xtc};

#[repr(C)]
struct View {
    width: i16,
    height: i16,
    hints: i16,
    top: i16,
    spacing: i16,
    header: i16,
    side: i16,
    menu: i16,
    row: i16,
    radius: u8,
}
impl View {
    fn screen(&self) -> Rect {
        Rect {
            x: 0,
            y: 0,
            w: self.width,
            h: self.height,
        }
    }
}

#[repr(C)]
struct Insets {
    top: i16,
    right: i16,
    bottom: i16,
    left: i16,
}

#[repr(C)]
struct Panel {
    width: i16,
    height: i16,
    top: i16,
    bottom: i16,
    bar: i16,
    mode: u8,
    title: u8,
}
#[repr(C)]
struct Footer {
    kind: u8,
    ui_theme: u8,
    touch: u8,
}

#[repr(C)]
struct FileArea {
    safe: Rect,
    hints: i16,
    side: i16,
    icons: bool,
    extensions: bool,
}

// SAFETY: StartupResources owns the static labels and the display receipt.
// Renderer queries copy values under the caller's lock and keep no pointers.
unsafe extern "C" {
    pub(super) static XP_BOOT_VERSION: *const u8;
    pub(super) static XP_BOOT_PRODUCT: *const u8;
    pub(super) safe fn xp_boot_panic() -> *const u8;
    #[cfg(not(crust_shipping))]
    pub(super) safe fn logStartupActivity(crash: bool, entering: bool);
    pub(super) fn xp_boot_forget(slot: *mut core::ffi::c_void);
    pub(super) safe fn xp_boot_failed() -> !;

    safe fn xp_reader_view() -> View;
    safe fn xp_reader_rect(header: bool) -> Rect;
    safe fn xp_reader_insets() -> Insets;
    safe fn xp_panel_has_touch() -> bool;
    safe fn xp_files_area() -> FileArea;
    safe fn xp_xtc_panel() -> Panel;
    safe fn xp_xtc_footer() -> Footer;
}

pub(super) fn boot() -> view::Layout {
    let view = xp_reader_view();
    view::Layout {
        screen: view.screen(),
        title_font: UI_10,
        small_font: SMALL,
        side_padding: view.side,
        top_padding: view.top,
        header_height: view.header,
        spacing: view.spacing,
        ..view::Layout::default()
    }
}

#[inline(never)]
pub(super) fn selection(out: &mut selection::Layout) {
    let view = xp_reader_view();
    out.screen = view.screen();
    out.safe = xp_reader_rect(false);
    let edge = xp_reader_insets();
    out.top = edge.top;
    out.right = edge.right;
    out.bottom = edge.bottom;
    out.left = edge.left;
    out.spacing = view.spacing;
    out.padding = view.menu;
    out.top_padding = view.top;
    out.line_height = 0;
    out.label_width = 0;
    out.label_height = 0;
    out.action_font = scale().0;
    out.touch = u8::from(xp_panel_has_touch());
    out.radius = view.radius;
    out.lookup_hidden = 0;
    out.reserved = 0;
}

#[inline(never)]
pub(super) fn manual(out: Option<&mut koreader::Layout>, body: i32, sync: bool) {
    let Some(layout) = out else {
        refresh(body as i16);
        return;
    };
    let view = xp_reader_view();
    // Publication is also required on the reservation-only path above.
    let tokens = refresh(body as i16);
    let style = &mut layout.list;
    style.screen = view.screen();
    let Insets {
        top,
        right,
        bottom,
        left,
    } = xp_reader_insets();
    style.area = Rect {
        x: left,
        y: top,
        w: view.width - left - right,
        h: view.height - top - bottom,
    };
    layout.safe = xp_reader_rect(false);
    if sync {
        layout.header = xp_reader_rect(true);
    } else {
        layout.header = Rect {
            x: 0,
            y: view.top,
            w: view.width,
            h: view.header,
        };
    }
    let (small, font) = scale();
    style.font = font;
    // FreeInkUICore.h DeviceContext::minTouchSize.
    style.min_touch = tokens.min_touch_size.max(44);
    style.row_height = if xp_panel_has_touch() {
        tokens.row_height
    } else {
        view.row
    };
    style.row_gap = tokens.gap;
    style.inset = tokens.inset;
    style.padding = tokens.padding;
    style.radius = tokens.radius;
    style.selection = tokens.selection;
    style.bold = u8::from(tokens.bold);
    layout.small_font = small;
    layout.fixed_font = UI_10;
    layout.header_bottom = view.top + view.header;
    layout.hints_height = view.hints;
    layout.spacing = view.spacing;
    layout.space_xs = tokens.space_xs;
    layout.space_sm = tokens.space_sm;
    layout.space_md = tokens.space_md;
    layout.space_lg = tokens.space_lg;
    layout.touch = u8::from(xp_panel_has_touch());
}

#[inline(always)]
pub(super) fn files(layout: &mut file_view::Layout) -> (bool, bool) {
    let area = xp_files_area();
    layout.theme.safe = area.safe;
    layout.theme.help_font = SMALL;
    layout.hints_height = area.hints;
    layout.side_padding = area.side;
    (area.icons, area.extensions)
}

#[repr(C)]
pub(crate) struct Status {
    pub width: i16,
    pub bottom_edge: i16,
    pub top: i16,
    pub bar: i16,
    pub mode: u8,
    pub title: u8,
}
pub(super) fn status() -> Status {
    let p = xp_xtc_panel();
    Status {
        width: p.width,
        bottom_edge: p.height - p.bottom,
        top: p.top,
        bar: p.bar,
        mode: p.mode,
        title: p.title,
    }
}

#[inline(never)]
pub(super) fn chapters(layout: &mut xtc::Layout) {
    let view = xp_reader_view();
    layout.screen = view.screen();
    layout.safe = xp_reader_rect(false);
    let font = scale().1;
    let footer = xp_xtc_footer();
    layout.title_font = UI_12;
    layout.hint_font = if footer.ui_theme == 0 { UI_10 } else { SMALL };
    layout.top_padding = view.top;
    layout.header_height = view.header;
    layout.spacing = view.spacing;
    // The stored choice drives the footer even when installing it failed.
    // The list uses the installed kind instead.
    layout.footer_style = match footer.ui_theme {
        3 => 2,
        1 | 2 | 4 => 1,
        _ => 0,
    };
    layout.touch = footer.touch;
    layout.list.font = font;
    style_list(&mut layout.list, Theme::installed(footer.kind));
}
