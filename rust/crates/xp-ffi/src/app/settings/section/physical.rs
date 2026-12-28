//! Physical services used during one Settings visit.
use super::*;

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct Buttons {
    pub order: [u8; 4],
    pub language: u8,
    pub theme: u8,
    pub padding: i16,
}

#[repr(C)]
pub(super) struct Facts {
    pub fonts: [i32; 3],
    pub edge_buttons: bool,
    pub buttons: Buttons,
    /// Title, prompt and progress text, zero on boards without calibration.
    pub calibration: [u16; 3],
}

type Raw = *mut c_void;
unsafe extern "C" {
    safe fn xp_settings_facts() -> Facts;
    fn xp_settings_active_font() -> *const c_char;
    safe fn xp_settings_wifi_active() -> bool;
    safe fn xp_settings_disconnect();
    pub(super) safe fn xp_settings_prepare_restart() -> bool;
    pub(super) safe fn xp_settings_restart();
    pub(super) safe fn xp_settings_calibrate() -> bool;
    fn xp_settings_option(popup: Raw, index: u32) -> *const c_char;
    pub(super) safe fn xp_settings_clear();
}

pub(super) fn facts() -> Facts {
    xp_settings_facts()
}

pub(super) fn disconnect() -> bool {
    if !xp_settings_wifi_active() {
        return false;
    }
    xp_settings_disconnect();
    true
}

// The caller holds RenderLock and ends the borrow before binding another font.
pub(super) fn active_font(
    _guard: &<app::App as xp_ui::app::Services<app::Owner>>::RenderGuard,
) -> &CStr {
    // SAFETY: activeUiFontName always returns a terminated name under the lock.
    unsafe { CStr::from_ptr(xp_settings_active_font()) }
}

/// # Safety
/// The caller must be handling selection of this index in the editor's live popup.
pub(super) unsafe fn option(editor: &Editor, index: u32) -> &CStr {
    // SAFETY: the popup owns the terminated label through the selection callback.
    CStr::from_ptr(xp_settings_option(editor.popup, index))
}
