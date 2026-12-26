// SAFETY(unsafe_code): The native vector and refresh context share one placement slot.
use crate::{plugin, settings::table::scan};
use core::{ffi::c_void, mem::MaybeUninit};

type Raw = *mut c_void;
extern "C" {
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

struct Refresh(Raw);

impl Drop for Refresh {
    fn drop(&mut self) {
        // SAFETY: prepareSubscriptions replaced the vector in this slot.
        unsafe { xp_settings_release_plugins(self.0) }
    }
}

#[inline(never)]
pub(super) fn refresh(enabled: bool) {
    let mut slot = scan::Storage::uninit();
    let count = scan::entries(&mut slot, enabled);
    let raw = slot.as_mut_ptr().cast();
    let mut kept = 0;
    for i in 0..count {
        let (mut js, mut device, mut manifest) = (false, false, false);
        // SAFETY: the vector still has count entries and the three outputs are disjoint.
        let quarantined =
            unsafe { xp_settings_plugin(raw, i, &mut js, &mut device, &mut manifest) };
        if !plugin::xp_plugin_discoverable(quarantined, js, device, manifest) {
            continue;
        }
        if kept != i {
            // SAFETY: kept < i < count. Move into a rejected or previously moved entry.
            unsafe { xp_settings_keep(raw, kept, i) };
        }
        kept += 1;
    }
    let mut ops = MaybeUninit::uninit();
    // SAFETY: the first kept entries are live. The native call consumes the
    // vector, constructs the refresh in place and initializes the callbacks.
    let table = unsafe { xp_settings_subscriptions(raw, kept, ops.as_mut_ptr()) };
    let _guard = Refresh(raw);
    // SAFETY: the native table has eight entries. The guard keeps the
    // callback context alive until the last synchronous access.
    unsafe { plugin::xp_plugin_subscriptions(table.cast(), ops.as_ptr()) };
}
