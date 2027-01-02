use super::Handle;
use crust_board::c3::{FLASH, FlashPort};
use crust_flash::{Settings, c3::ReaderFlash, update};
use esp_bootloader_esp_idf::partitions::{FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN};
use static_cell::StaticCell;

pub(crate) type Nvs<'a> = Settings<FlashRegion<'a, 'static>>;

// The application and the installed-image check must use the same
// unique marker, including when two different boards share one chip.
pub(crate) const BOARD_TAG: &str = concat!("CROSSPOINT-BOARD-V1:", env!("CRUST_PROFILE"), ";");

#[unsafe(no_mangle)]
extern "C" fn board_update_tag() -> *const u8 {
    BOARD_TAG.as_ptr()
}

#[unsafe(no_mangle)]
extern "C" fn board_update_tag_length() -> usize {
    BOARD_TAG.len()
}

/// Discover the installed layout once. An unexpected table or mapping must
/// disable all flash writes, including confirmation of a pending update.
pub(crate) fn bind(flash: FlashStorage<'static>) {
    static DRIVER: StaticCell<FlashStorage<'static>> = StaticCell::new();
    let mut buffer = [0; PARTITION_TABLE_MAX_LEN];
    let result = ReaderFlash::open_for(
        DRIVER.init(flash),
        &mut buffer,
        update::Target {
            chip: if cfg!(feature = "esp32s3") { 9 } else { 20 },
            revision: esp_hal::efuse::chip_revision().combined(),
            board: env!("CRUST_PROFILE").as_bytes(),
        },
    );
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

#[cfg(not(feature = "picco"))]
mod card;

// Picco has one application partition and cannot stage a second image.
#[cfg(feature = "picco")]
#[unsafe(no_mangle)]
extern "C" fn xp_update_from_card(
    _path: *const u8,
    _progress: Option<unsafe extern "C" fn(usize, usize, Handle)>,
    _owner: Handle,
) -> u32 {
    4
}

#[unsafe(no_mangle)]
extern "C" fn xp_update_restart() -> ! {
    super::super::board_restart()
}
