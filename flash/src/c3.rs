//! ESP adapter for the installed dual-slot and Picco tables. All writes use the bootloader
//! crate's checked regions. The actual running slot comes from the MMU.
use crate::{
    Error, Result, Settings,
    update::{Device, SLOT_SIZE, Slot, Target},
};
use esp_bootloader_esp_idf::partitions::{
    AppPartitionSubType::{Ota0, Ota1},
    DataPartitionSubType::{Nvs, Ota, Spiffs},
    FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionEntry,
    PartitionType::{App, Data},
    read_partition_table,
};

pub struct ReaderFlash<'a, 'd> {
    flash: &'a mut FlashStorage<'d>,
    running: Slot,
    nvs: PartitionEntry,
    ota: PartitionEntry,
    inactive: Option<PartitionEntry>,
    target: Target,
    fonts: Option<PartitionEntry>,
}

impl<'a, 'd> ReaderFlash<'a, 'd> {
    pub fn open(
        flash: &'a mut FlashStorage<'d>,
        buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
    ) -> Result<Self> {
        Self::open_for(
            flash,
            buffer,
            Target::xteink(esp_hal::efuse::chip_revision().combined()),
        )
    }

    pub fn open_for(
        flash: &'a mut FlashStorage<'d>,
        buffer: &mut [u8; PARTITION_TABLE_MAX_LEN],
        target: Target,
    ) -> Result<Self> {
        let table = read_partition_table(flash, buffer).map_err(|_| Error::Layout)?;
        let entry = |kind, offset, size| {
            table
                .find_partition(kind)
                .map_err(|_| Error::Layout)?
                .filter(|p| p.offset() == offset && p.len() == size && p.flags() == 0)
                .ok_or(Error::Layout)
        };
        if target.board == b"picco" {
            // partitions_picco.csv:5-9. Stock recovery owns the factory
            // image and OTA records. No second slot exists for in-app OTA.
            let first = entry(App(Ota0), 0xe0000, 0xe70000)?;
            entry(
                App(esp_bootloader_esp_idf::partitions::AppPartitionSubType::Factory),
                0x20000,
                0xc0000,
            )?;
            if table
                .booted_partition()
                .map_err(|_| Error::BootSelection)?
                .is_none_or(|running| running.offset() != first.offset())
            {
                return Err(Error::BootSelection);
            }
            return Ok(Self {
                flash,
                running: Slot::First,
                target,
                nvs: entry(Data(Nvs), 0x9000, 0xc000)?,
                ota: entry(Data(Ota), 0x15000, 0x2000)?,
                inactive: None,
                fonts: None,
            });
        }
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
            inactive: Some(inactive),
            target,
            fonts: entry(Data(Spiffs), 0xc90000, 0x360000)
                .ok()
                .filter(|p| p.label_as_str() == "spiffs"),
        })
    }

    /// Optional raw CPF2 storage. The application maps a slot only after
    /// checking the physical offset and capacity returned with the loan.
    pub fn font_cache(&mut self) -> Result<(u32, FlashRegion<'_, 'd>)> {
        let fonts = self.fonts.as_ref().ok_or(Error::Layout)?;
        let offset = fonts.offset();
        let region = fonts
            .as_flash_region(self.flash)
            .map_err(|_| Error::Layout)?;
        Ok((offset, region))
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
        self.target
    }
    fn inactive(&mut self) -> Result<impl embedded_storage::nor_flash::NorFlash> {
        self.inactive
            .as_ref()
            .ok_or(Error::Layout)?
            .as_flash_region(self.flash)
            .map_err(|_| Error::Layout)
    }
    fn otadata(&mut self) -> Result<impl embedded_storage::nor_flash::NorFlash> {
        self.inactive.as_ref().ok_or(Error::Layout)?;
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
