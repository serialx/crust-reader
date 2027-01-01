use super::*;
use crust_board::c3::{FLASH, FlashPort};
use crust_flash::{Settings, c3::ReaderFlash, update};
use esp_bootloader_esp_idf::partitions::{FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN};
use static_cell::StaticCell;

pub(crate) type Nvs<'a> = Settings<FlashRegion<'a, 'static>>;

/// Discover the installed layout once. An unexpected table or mapping must
/// disable all flash writes, including confirmation of a pending update.
pub(crate) fn bind(flash: FlashStorage<'static>) {
    static DRIVER: StaticCell<FlashStorage<'static>> = StaticCell::new();
    let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
    #[cfg(feature = "buffered")]
    let result = ReaderFlash::open_for(
        DRIVER.init(flash),
        &mut buffer,
        update::Target {
            chip: if cfg!(feature = "esp32s3") { 9 } else { 20 },
            revision: esp_hal::efuse::chip_revision().combined(),
            board: env!("CRUST_PROFILE").as_bytes(),
        },
    );
    #[cfg(feature = "esp32c3")]
    let result = ReaderFlash::open(DRIVER.init(flash), &mut buffer);
    match result {
        Ok(device) => {
            FLASH.get_or_init(|| FlashPort::new(device));
        }
        Err(error) => esp_println::println!("Flash unavailable: {:?}", error),
    }
}

/// The storage task must remain able to serve card reads while an update
/// owns flash. Do not wait here for the update to release the mutex.
pub(crate) fn settings<T>(op: impl FnOnce(&mut Nvs<'_>) -> T) -> Option<T> {
    let mut device = FLASH.try_get()?.try_lock().ok()?;
    Some(op(&mut device.settings().ok()?))
}

pub(crate) fn confirm() -> bool {
    let Some(mut device) = FLASH.try_get().and_then(|p| p.try_lock().ok()) else {
        return false;
    };
    cfg!(feature = "picco") || update::confirm(&mut *device).is_ok()
}

#[unsafe(no_mangle)]
extern "C" fn xp_update_partition() -> u32 {
    if cfg!(feature = "picco") {
        return 0;
    }
    FLASH.try_get().map_or(0, |_| update::SLOT_SIZE as u32)
}

// The release lookup, response body and file-picker callbacks belong to
// the source adapters. Keep the probe closed until it has a file reader.
unavailable! {
    xp_update_active(*const c_char) -> bool = false;
    xp_update_check(Handle,Handle,Handle);
    xp_update_close_manifest(Handle,Handle);
    xp_update_crc(*const c_char,*mut u32) -> bool = false;
    xp_update_delete(*const c_char,*mut bool) -> bool = false;
    xp_update_directory(*const c_char,*const c_char) -> bool = false;
    xp_update_end_flash(Handle);
    xp_update_end_ota(Handle);
    xp_update_end_probe(Handle);
    xp_update_filename(*const c_char,*const c_char,*const c_char,*mut c_char);
    xp_update_install(Handle,Handle,Handle,ReadOnly,Handle);
    xp_update_magic(*const c_char) -> bool = false;
    xp_update_matches(*const c_char,u32) -> bool = false;
    xp_update_newer(Handle) -> bool = false;
    xp_update_open_manifest(Handle,Handle,Handle) -> bool = false;
    xp_update_ota_url(Handle,bool) -> ReadOnly = Default::default();
    xp_update_probe(Handle,*const u8,*mut u32) -> bool = false;
    xp_update_sizes(Handle,*mut u32,*mut u32);
    xp_update_station();
    xp_update_url() -> *const c_char = Default::default();
    xp_update_validation(Handle,Handle,*const u8,u32);
    xp_update_write(Handle,Handle,*const u8,ReadOnly,Handle);
}

#[unsafe(no_mangle)]
extern "C" fn xp_update_restart() -> ! {
    super::super::board_restart()
}
