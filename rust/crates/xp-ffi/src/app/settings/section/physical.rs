//! Synchronous loans from XP_SECTION_PHYSICAL.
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
#[repr(C)]
pub(super) struct Physical {
    facts: unsafe extern "C" fn(*mut Facts),
    pub number: unsafe extern "C" fn(*mut c_char, *const c_char, u32),
    pub active_font: unsafe extern "C" fn() -> *const c_char,
    pub font_bound: unsafe extern "C" fn(*const c_char, bool, bool),
    pub disconnect: unsafe extern "C" fn() -> bool,
    pub prepare_restart: unsafe extern "C" fn() -> bool,
    pub restart: unsafe extern "C" fn(),
    pub calibrate: unsafe extern "C" fn() -> bool,
    pub option: unsafe extern "C" fn(Raw, u32) -> *const c_char,
    pub clear: unsafe extern "C" fn(),
    scan: unsafe extern "C" fn(Raw, *const plugin::Roots, *mut plugin::Locations),
    finish_scan: unsafe extern "C" fn(Raw) -> usize,
    plugin: unsafe extern "C" fn(Raw, usize, *mut bool, *mut bool, *mut bool) -> bool,
    keep: unsafe extern "C" fn(Raw, usize, usize),
    subscriptions:
        unsafe extern "C" fn(Raw, usize, *mut plugin::Subscriptions) -> *mut plugin::Subscriber,
    release_plugins: unsafe extern "C" fn(Raw),
}
extern "C" {
    pub(super) static XP_SECTION_PHYSICAL: Physical;
}

// A language child may have changed the layout, so nothing keeps this.
#[inline(never)]
pub(super) fn facts() -> Facts {
    let mut facts = MaybeUninit::uninit();
    unsafe {
        (XP_SECTION_PHYSICAL.facts)(facts.as_mut_ptr());
        facts.assume_init()
    }
}

// Reuse the native directory and manifest services, in the same order as
// scanPlugins and refreshSubscriptions. Each phase destroys its previous loan.
#[inline(never)]
pub(super) unsafe fn subscriptions(enabled: bool) {
    let p = &XP_SECTION_PHYSICAL;
    let mut storage = MaybeUninit::<[usize; 96]>::uninit();
    let raw = storage.as_mut_ptr().cast();
    let mut ops = MaybeUninit::uninit();
    (p.scan)(
        raw,
        if enabled {
            &plugin::xp_plugin_roots
        } else {
            ptr::null()
        },
        ops.as_mut_ptr(),
    );
    if enabled {
        plugin::xp_plugin_scan(ops.as_ptr(), false);
    }
    let mut kept = 0;
    for i in 0..(p.finish_scan)(raw) {
        let (mut js, mut device, mut manifest) = (false, false, false);
        let quarantined = (p.plugin)(raw, i, &mut js, &mut device, &mut manifest);
        if plugin::xp_plugin_discoverable(quarantined, js, device, manifest) {
            if kept != i {
                (p.keep)(raw, kept, i);
            }
            kept += 1;
        }
    }
    let mut ops = MaybeUninit::uninit();
    let table = (p.subscriptions)(raw, kept, ops.as_mut_ptr());
    plugin::xp_plugin_subscriptions(table.cast(), ops.as_ptr());
    (p.release_plugins)(raw);
}
