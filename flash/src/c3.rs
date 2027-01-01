//! C3 adapter for an installed X3/X4 table. All writes use the bootloader
//! crate's checked regions. The actual running slot comes from the MMU.
use crate::{
    Error, Result, Settings,
    update::{Device, SLOT_SIZE, Slot, Target},
};
use esp_bootloader_esp_idf::partitions::{
    AppPartitionSubType::{Ota0, Ota1},
    DataPartitionSubType::{Nvs, Ota},
    FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionEntry,
    PartitionType::{App, Data},
    read_partition_table,
};

pub struct ReaderFlash<'a, 'd> {
    flash: &'a mut FlashStorage<'d>,
    running: Slot,
    nvs: PartitionEntry,
    ota: PartitionEntry,
    inactive: PartitionEntry,
}

impl<'a, 'd> ReaderFlash<'a, 'd> {
    pub fn open(
        flash: &'a mut FlashStorage<'d>,
        buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self> {
        let table = read_partition_table(flash, buffer).map_err(|_| Error::Layout)?;
        let entry = |kind, offset, size| {
            table
                .find_partition(kind)
                .map_err(|_| Error::Layout)?
                .filter(|p| p.offset() == offset && p.len() == size && p.flags() == 0)
                .ok_or(Error::Layout)
        };
        let first = entry(App(Ota0), 0x10000, SLOT_SIZE as u32)?;
        let second = entry(App(Ota1), 0x650000, SLOT_SIZE as u32)?;
        let nvs = entry(Data(Nvs), 0x9000, 0x5000)?;
        let ota = entry(Data(Ota), 0xe000, 0x2000)?;
        let app = table
            .booted_partition()
            .map_err(|_| Error::BootSelection)?
            .ok_or(Error::BootSelection)?;
        let (running, inactive) = match app.offset() {
            0x10000 => (Slot::First, second),
            0x650000 => (Slot::Second, first),
            _ => return Err(Error::BootSelection),
        };
        Ok(Self {
            flash,
            running,
            nvs,
            ota,
            inactive,
        })
    }

    /// Loan the checked font cache while the board holds the shared flash lock.
    #[inline(never)]
    pub fn font_cache(&mut self, base: u32, capacity: u32) -> Option<FlashRegion<'_, 'd>> {
        let mut bytes = [0; PARTITION_TABLE_MAX_LEN];
        let table = read_partition_table(self.flash, &mut bytes).ok()?;
        let entry = table
            .find_partition(Data(
                esp_bootloader_esp_idf::partitions::DataPartitionSubType::Spiffs,
            ))
            .ok()??;
        if (entry.offset(), entry.len()) != (base, capacity) || entry.label_as_str() != "spiffs" {
            return None;
        }
        entry.as_flash_region(self.flash).ok()
    }

    pub fn settings(&mut self) -> Result<Settings<FlashRegion<'_, 'd>>> {
        Ok(Settings::new(
            self.nvs
                .as_flash_region(self.flash)
                .map_err(|_| Error::Layout)?,
        ))
    }
}

impl Device for ReaderFlash<'_, '_> {
    fn running(&self) -> Slot {
        self.running
    }
    fn target(&self) -> Target {
        Target::xteink(esp_hal::efuse::chip_revision().combined())
    }
    fn inactive(&mut self) -> Result<impl embedded_storage::nor_flash::NorFlash> {
        self.inactive
            .as_flash_region(self.flash)
            .map_err(|_| Error::Layout)
    }
    fn otadata(&mut self) -> Result<impl embedded_storage::nor_flash::NorFlash> {
        self.ota
            .as_flash_region(self.flash)
            .map_err(|_| Error::Layout)
    }
}

/// The product uses the universal base address for the station. Keep that
/// address when identifying the device to services, even in AP mode.
pub fn station_address() -> [u8; 6] {
    use esp_hal::efuse::{InterfaceMacAddress, interface_mac_address};
    let mac = interface_mac_address(InterfaceMacAddress::Station);
    let mut result = [0; 6];
    result.copy_from_slice(mac.as_bytes());
    result
}
