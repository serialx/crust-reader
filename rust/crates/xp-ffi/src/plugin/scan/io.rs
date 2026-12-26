// SAFETY(unsafe_code): The HAL constructs C++ handles in borrowed slots and the loop owns the native subscriber array.
use super::scan::{refresh, subscribe, Entry};
use super::*;
use crate::font_sd::{xp_native_sd_handle_destroy, xp_native_sd_handle_init};
use crate::hal::sd::{xp_web_sd_is_dir, xp_web_sd_name, xp_web_sd_next, xp_web_sd_open};
use xp_core::sdfont::io::Slot;

pub(in crate::plugin) struct File<'a>(&'a mut MaybeUninit<Slot>);
impl<'a> File<'a> {
    pub(in crate::plugin) fn new(slot: &'a mut MaybeUninit<Slot>) -> Self {
        // SAFETY: the exclusive borrow keeps the slot in place until Drop.
        unsafe { xp_native_sd_handle_init(slot.as_mut_ptr()) };
        Self(slot)
    }
    pub(in crate::plugin) fn open(&mut self, root: &CStr) -> bool {
        // SAFETY: the root is terminated and the handle is initialized.
        unsafe { xp_web_sd_open(self.0.as_mut_ptr(), root.as_ptr()) }
    }
    pub(in crate::plugin) fn next(&mut self, child: &mut File<'_>) -> bool {
        // SAFETY: parent and child have distinct live slots. The HAL replaces the previous entry.
        unsafe { xp_web_sd_next(self.0.as_mut_ptr(), child.0.as_mut_ptr()) }
    }
    pub(in crate::plugin) fn directory(&mut self) -> bool {
        // SAFETY: the HAL only inspects the live handle.
        unsafe { xp_web_sd_is_dir(self.0.as_mut_ptr()) }
    }
    pub(in crate::plugin) fn name(&mut self, out: &mut [u8]) -> usize {
        // SAFETY: the exclusive name buffer has the passed capacity.
        if unsafe { xp_web_sd_name(self.0.as_mut_ptr(), out.as_mut_ptr().cast(), out.len()) } == 0 {
            return 0;
        }
        zbytes(out).len()
    }
}
impl Drop for File<'_> {
    fn drop(&mut self) {
        // SAFETY: the slot still holds its sole native object.
        unsafe { xp_native_sd_handle_destroy(self.0.as_mut_ptr()) }
    }
}

pub(in crate::plugin) fn publish(entries: &[Entry]) {
    // SAFETY: boot and Settings run on the loop task outside the app-task
    // subscriber loans. The backing array in PluginEventIo.cpp is writable.
    let table = unsafe { &mut *drain::xp_event_table().cast_mut() };
    subscribe(entries.iter().filter_map(Entry::subscription), table);
}

/// Boot calls this before the first activity starts.
#[no_mangle]
pub extern "C" fn xp_plugin_refresh(enabled: bool) {
    refresh(enabled);
}
