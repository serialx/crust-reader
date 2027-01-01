use super::Handle;
use crust_board::c3::{FLASH, FlashPort};
use crust_flash::{Settings, c3::ReaderFlash, update};
use esp_bootloader_esp_idf::partitions::{FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN};
use static_cell::StaticCell;

pub(crate) type Nvs<'a> = Settings<FlashRegion<'a, 'static>>;

// The application and the installed-image check must use the same
// unique marker, including when two different boards share one chip.
#[cfg(feature = "buffered")]
pub(crate) const BOARD_TAG: &str = concat!("CROSSPOINT-BOARD-V1:", env!("CRUST_PROFILE"), ";");

#[cfg(feature = "buffered")]
#[unsafe(no_mangle)]
extern "C" fn board_update_tag() -> *const u8 {
    BOARD_TAG.as_ptr()
}

#[cfg(feature = "buffered")]
#[unsafe(no_mangle)]
extern "C" fn board_update_tag_length() -> usize {
    BOARD_TAG.len()
}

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

mod card;

#[unsafe(no_mangle)]
extern "C" fn xp_update_restart() -> ! {
    super::super::board_restart()
}
