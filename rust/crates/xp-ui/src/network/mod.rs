#![deny(unsafe_code)]
pub mod calibre;
pub mod calibre_view;
pub mod ffi;
pub mod leave;
pub mod modes;
pub mod modes_owner;
pub mod usb;
pub mod usb_view;
pub mod web;
pub mod web_view;

#[cfg(any(test, feature = "legacy-network-oracles"))]
pub mod legacy_wifi;
mod view;
pub mod wifi;
pub mod wifi_view;

pub mod wifi_owner;
pub mod wifi_physical;
pub mod wifi_resources;

#[cfg(test)]
#[path = "../../../xp-ffi/src/app/stable_owner.rs"]
mod stable_owner;

/// Write four decimal octets, with the same trailing NUL as the picker.
#[inline(never)]
pub fn ipv4(address: u32, output: &mut [u8]) -> usize {
    let Some(bytes) = output.first_chunk_mut::<16>() else {
        return 0;
    };
    let mut n = 0;
    for octet in address.to_ne_bytes() {
        let mut place = 100;
        while place != 0 {
            if place == 1 || octet >= place {
                bytes[n] = b'0' + octet / place % 10;
                n += 1;
            }
            place /= 10;
        }
        bytes[n] = b'.';
        n += 1;
    }
    bytes[n - 1] = 0;
    n - 1
}

/// Catalog and Wi-Fi lists use the installed shape with the caller's device area and font.
#[inline(never)]
pub fn style_list(list: &mut crate::list::Style, theme: crate::theme::Theme) {
    list.row_height = theme.list_row_height();
    list.row_gap = theme.list_row_gap();
    list.inset = theme.list_inset();
    list.padding = theme.list_side_padding();
    list.scroll_width = theme.list_scroll_width();
    list.radius = theme.list_row_radius() as u8;
    list.selection = theme.list_selection_style() as u8;
    list.scroll_left = theme.list_scroll_side() as u8;
    list.bold = u8::from(theme.list_title_bold());
}
