// SAFETY(unsafe_code): PluginLocations constructs a native scan in caller-owned, aligned storage.
use crate::plugin;
use core::{ffi::c_void, mem::MaybeUninit};

pub(crate) type Storage = MaybeUninit<[usize; 96]>;
extern "C" {
    fn xp_settings_plugins_begin(
        storage: *mut c_void,
        roots: *const plugin::Roots,
        ops: *mut plugin::scan_oracle::Locations,
    );
    fn xp_settings_plugins_end(storage: *mut c_void);
}

fn scan(slot: &mut Storage, enabled: bool, existence: bool) -> bool {
    let roots = if enabled {
        &plugin::xp_plugin_roots
    } else {
        core::ptr::null()
    };
    let mut ops = MaybeUninit::uninit();
    let raw = slot.as_mut_ptr().cast();
    // SAFETY: beginScan checks the slot size and alignment and constructs
    // the scan even with null roots. The root strings are static.
    unsafe { xp_settings_plugins_begin(raw, roots, ops.as_mut_ptr()) };
    // SAFETY: non-null roots initialize the callbacks, which borrow this
    // slot until the synchronous scan returns.
    enabled && unsafe { plugin::scan_oracle::xp_plugin_scan(ops.as_ptr(), existence) }
}

#[inline(never)]
pub(super) fn installed() -> bool {
    let mut slot = Storage::uninit();
    let found = scan(&mut slot, true, true);
    // SAFETY: this same slot still contains the scan. End destroys it and its entries.
    unsafe { xp_settings_plugins_end(slot.as_mut_ptr().cast()) };
    found
}
