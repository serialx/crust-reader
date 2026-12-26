// SAFETY(unsafe_code): Native renderer queries return only fixed-width values.
//! Sample the installed theme and renderer at the point of use. Only KOReader
//! publishes shared tokens. Its reservation call publishes without measuring.

// UIScale.h and BuiltinFontIds.h select the same fixed tier on every board.
const SMALL: i32 = -1769521860;
const UI_10: i32 = 1322569422;
const UI_12: i32 = 1831230762;
fn scale() -> (i32, i32) {
    (UI_10, UI_12)
}
use xp_ui::{boot::view, dictionary::selection, scene::Rect};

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

// SAFETY: Each leaf returns values under the caller's render lock. No geometry
// or pointer is kept between calls.
unsafe extern "C" {
    safe fn xp_reader_view() -> View;
    safe fn xp_reader_rect(header: bool) -> Rect;
    safe fn xp_reader_insets() -> Insets;
    safe fn xp_panel_has_touch() -> bool;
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
