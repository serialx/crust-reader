//! Physical services used during one Settings visit.
use super::*;
use crate::plugin;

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
    fn xp_settings_font_bound(name: *const c_char, ok: bool, vector: bool);
    safe fn xp_settings_wifi_active() -> bool;
    safe fn xp_settings_disconnect();
    pub(super) safe fn xp_settings_prepare_restart() -> bool;
    pub(super) safe fn xp_settings_restart();
    pub(super) safe fn xp_settings_calibrate() -> bool;
    fn xp_settings_option(popup: Raw, index: u32) -> *const c_char;
    pub(super) safe fn xp_settings_clear();
    fn xp_settings_finish_scan(storage: Raw) -> usize;
    fn xp_settings_plugin(
        storage: Raw,
        i: usize,
        js: *mut bool,
        device: *mut bool,
        manifest: *mut bool,
    ) -> bool;
    fn xp_settings_keep(storage: Raw, to: usize, from: usize);
    fn xp_settings_subscriptions(
        storage: Raw,
        kept: usize,
        ops: *mut plugin::Subscriptions,
    ) -> *mut plugin::Subscriber;
    fn xp_settings_release_plugins(storage: Raw);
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
pub(super) fn active_font(_guard: &app::RenderGuard) -> &CStr {
    // SAFETY: activeUiFontName always returns a terminated name under the lock.
    unsafe { CStr::from_ptr(xp_settings_active_font()) }
}

pub(super) fn font_bound(name: &CStr, ok: bool, vector: bool) {
    // SAFETY: uiFontBound copies the name before returning.
    unsafe { xp_settings_font_bound(name.as_ptr(), ok, vector) }
}

// The caller is in the selection callback of this live popup.
pub(super) fn option(editor: &Editor, index: u32) -> &CStr {
    // SAFETY: the editor owns the popup. The selected label is terminated
    // and stays alive through the selection callback.
    unsafe { CStr::from_ptr(xp_settings_option(editor.popup, index)) }
}

struct Refresh(Raw);
impl Drop for Refresh {
    fn drop(&mut self) {
        // SAFETY: this guard is created only after the final placement construction.
        unsafe { xp_settings_release_plugins(self.0) }
    }
}

#[inline(never)]
pub(super) fn subscriptions(enabled: bool) {
    let mut storage = MaybeUninit::<[usize; 96]>::uninit();
    crate::settings::table::scan_plugins(&mut storage, enabled, false);
    let raw = storage.as_mut_ptr().cast();
    // SAFETY: finishScan replaces the scan in place by its entry vector.
    // Every move is to a lower index. prepareSubscriptions consumes it and
    // constructs the refresh context in the same storage until the guard drops.
    unsafe {
        let mut kept = 0;
        for i in 0..xp_settings_finish_scan(raw) {
            let (mut js, mut device, mut manifest) = (false, false, false);
            let quarantined = xp_settings_plugin(raw, i, &mut js, &mut device, &mut manifest);
            if plugin::xp_plugin_discoverable(quarantined, js, device, manifest) {
                if kept != i {
                    xp_settings_keep(raw, kept, i);
                }
                kept += 1;
            }
        }
        let mut ops = MaybeUninit::uninit();
        let table = xp_settings_subscriptions(raw, kept, ops.as_mut_ptr());
        let _guard = Refresh(raw);
        plugin::subscriptions(table.cast(), ops.as_ptr());
    }
}
