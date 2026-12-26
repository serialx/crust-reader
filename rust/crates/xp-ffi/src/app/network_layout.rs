// SAFETY(unsafe_code): The native leaf fills two disjoint, caller-owned destinations.
//! Live layout facts for the catalog family and the Wi-Fi picker.
use super::theme_tokens;
use xp_ui::{
    catalog::{state::BROWSER, view::Layout},
    list::Style,
    network::wifi_view,
    scene::Rect,
};

// BuiltinFontIds.h and UIScale.h. The NETL oracle uses those headers in
// both font configurations and checks every slot against the native layout.
const UI_10: i32 = 1322569422;
const UI_12: i32 = 1831230762;
const SMALL: i32 = -1769521860;
const NOTOSANS_12: i32 = 1597191560;
const NOTOSANS_14: i32 = -1413326613;

#[repr(C)]
struct Screen {
    hints: i16,
    touch: u8,
    language: u8,
    theme: u8,
    omit_fonts: bool,
}

// SAFETY: xp_catalog_physical.h accepts any initialized style and rectangle,
// borrows them only for this call and returns the remaining scalars by value.
unsafe extern "C" {
    #[link_name = "xp_native_network_screen"]
    safe fn screen(list: &mut Style, safe: &mut Rect, picker: bool) -> Screen;
}

pub(super) fn catalog(layout: &mut Layout, page: u8, notice: bool) -> u8 {
    let facts = screen(&mut layout.list, &mut layout.safe, false);
    layout.touch = facts.touch;
    layout.hints_height = facts.hints;
    layout.small_font = UI_10;
    layout.title_font = UI_12;
    if page == BROWSER && notice {
        layout.notice_font = if facts.omit_fonts {
            NOTOSANS_14
        } else {
            NOTOSANS_12
        };
    }
    facts.theme
}

pub(super) fn controls(layout: &mut Layout, body: i16) {
    let t = theme_tokens::refresh(body);
    layout.space_md = t.space_md;
    layout.button_height = t.row_height;
    layout.control_radius = t.control_radius;
}

pub(super) fn wifi(layout: &mut wifi_view::Layout) {
    let base = &mut layout.base;
    let facts = screen(&mut base.list, &mut base.safe, true);
    base.touch = facts.touch;
    base.small_font = UI_10;
    base.fixed_font = UI_10;
    base.help_font = SMALL;
    layout.legacy_body_font = UI_12;
    layout.language = facts.language;
    layout.theme = facts.theme;
}
