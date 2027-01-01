//! Persistent read-only font mappings. esp-hal exposes encrypted reads
//! with a temporary page but no mapping that survives return to the guest.
use crust_drivers::font::{BASE, CAPACITY, SLOT, Slots};
use esp_bootloader_esp_idf::partitions::{
    DataPartitionSubType, FlashRegion, FlashStorage, PARTITION_TABLE_MAX_LEN, PartitionType,
    read_partition_table,
};
use esp_hal::peripherals::MMU_TABLE;

const PAGE: u32 = 0x10000;
// Above the 0x640000-byte slot and below the end of the 8 MiB DROM window.
const FIRST: u32 = 112;
const DROM: u32 = 0x3c00_0000;

unsafe extern "C" {
    fn Cache_Invalidate_Addr(address: u32, size: u32);
}

#[inline(never)]
pub fn region<'a>(flash: &'a mut FlashStorage<'static>) -> Option<FlashRegion<'a, 'static>> {
    let mut bytes = [0; PARTITION_TABLE_MAX_LEN];
    let table = read_partition_table(flash, &mut bytes).ok()?;
    let entry = table
        .find_partition(PartitionType::Data(DataPartitionSubType::Spiffs))
        .ok()??;
    if (entry.offset(), entry.len()) != (BASE, CAPACITY) || entry.label_as_str() != "spiffs" {
        return None;
    }
    entry.as_flash_region(flash).ok()
}

fn invalidate(first: u32) {
    // SAFETY: each checked lease covers two complete 64 KiB pages owned by
    // this service. No reader may keep borrowing a page over unmap.
    unsafe { Cache_Invalidate_Addr(DROM + first * PAGE, SLOT) };
}

pub fn map(slots: &mut Slots, offset: u32, length: u32) -> u32 {
    let Some(slot) = slots.reserve(offset, length) else {
        return 0;
    };
    let first = FIRST + slot * 2;
    let table = MMU_TABLE::regs();
    if (first..first + 2).any(|i| table.entry(i as usize).read().invalid().bit_is_clear()) {
        slots.release(slot);
        return 0;
    }
    for i in 0..2 {
        let physical = (BASE + offset) / PAGE + i;
        table.entry((first + i) as usize).write(|w| {
            // SAFETY: this unoccupied entry and its page belong exclusively to
            // the reserved CPF2 slot. The physical page is in 16 MiB flash.
            unsafe { w.paddr().bits(physical as u8) };
            w.invalid().clear_bit()
        });
    }
    invalidate(first);
    DROM + first * PAGE
}

pub fn unmap(slots: &mut Slots, address: u32) -> bool {
    let delta = address.wrapping_sub(DROM + FIRST * PAGE);
    if !delta.is_multiple_of(SLOT) || !slots.release(delta / SLOT) {
        return false;
    }
    let first = FIRST + delta / PAGE;
    invalidate(first);
    for i in first..first + 2 {
        MMU_TABLE::regs()
            .entry(i as usize)
            .write(|w| w.invalid().set_bit());
    }
    true
}
