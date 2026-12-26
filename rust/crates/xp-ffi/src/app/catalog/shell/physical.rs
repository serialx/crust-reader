//! XP_CATALOG_PHYSICAL (include/xp_catalog_physical.h): named native leaves
//! for theme, radio and heap facts and native-only paint. No Rust targets.
use crate::http_transfer::abi::Bytes;
use core::ffi::{c_char, c_void};
use xp_ui::{catalog::view::Layout, scene::Rect};

pub(super) const WIFI_CONNECTED: u8 = 0;
pub(super) const WIFI_ADDRESS: u8 = 1;
pub(super) const WIFI_RADIO_ON: u8 = 2;
pub(super) const TRANSFER_WORDS: usize = 160;

#[repr(C)]
pub(super) struct Transfer {
    pub(super) client: *mut c_void,
    pub(super) file: *mut c_void,
}

#[repr(C)]
pub(super) struct Physical {
    pub(super) layout: unsafe extern "C" fn(*mut Layout, u8, u8) -> u8,
    pub(super) tokens: unsafe extern "C" fn(*mut Layout, i16),
    pub(super) search: unsafe extern "C" fn(i16) -> Search,
    pub(super) wifi: unsafe extern "C" fn(u8) -> u8,
    pub(super) heap: unsafe extern "C" fn(u8) -> u32,
    pub(super) transfer_init: unsafe extern "C" fn(*mut c_void, *mut Transfer, u8),
    pub(super) transfer_disposition: unsafe extern "C" fn(*const c_void) -> Bytes,
    pub(super) transfer_destroy: unsafe extern "C" fn(*mut c_void),
    pub(super) home_gesture: unsafe extern "C" fn(u8) -> u8,
    pub(super) header: Option<unsafe extern "C" fn(*const c_char, u8, Rect)>,
    pub(super) page_icon: Option<unsafe extern "C" fn(Rect, u8)>,
    pub(super) clip: Option<unsafe extern "C" fn(Rect, u8)>,
    pub(super) qr: Option<unsafe extern "C" fn(*const u8, usize, u8, *mut u8, usize) -> bool>,
}

#[repr(C)]
pub(super) struct Search {
    pub(super) minimum: i16,
    pub(super) offset: i16,
}

extern "C" {
    pub(super) static XP_CATALOG_PHYSICAL: Physical;
    pub(super) fn xp_native_catalog_window(region: Rect);
}
