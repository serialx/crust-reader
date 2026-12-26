// The runtime fixtures compile the shipping SD HAL. Deliberately leave file I/O
// undefined so an unexpected dependency on storage fails at link time.
use xp_core::sdfont::io::Slot;

unsafe extern "C" {
    pub(crate) fn xp_native_sd_handle_init(slot: *mut Slot);
    pub(crate) fn xp_native_sd_handle_destroy(slot: *mut Slot);
    pub(crate) fn xp_native_sd_file_read(slot: *mut Slot, bytes: *mut u8, length: usize) -> i32;
    pub(crate) fn xp_native_sd_file_close(slot: *mut Slot);
}
