//! The product's CPF2 directory owns the first sector and at most eight
//! 128 KiB slots. The directory and content hashes live in FlashBlobCache.
//! A borrowed slot is read-only until the last reference has been returned.
use embedded_storage::nor_flash::NorFlash;

pub const BASE: u32 = 0xc9_0000;
pub const CAPACITY: u32 = 0x36_0000;
pub const SLOT: u32 = 128 * 1024;
const DIRECTORY: u32 = 4096;
const SLOTS: u32 = 8;

#[derive(Default)]
pub struct Slots(u8);

fn span(offset: u32, length: u32) -> Option<u32> {
    let end = offset.checked_add(length)?;
    let slot = offset / SLOT;
    if length == 0 || slot > SLOTS || (end - 1) / SLOT != slot || slot == 0 && end > DIRECTORY {
        return None;
    }
    Some(slot)
}

impl Slots {
    pub fn reserve(&mut self, offset: u32, length: u32) -> Option<u32> {
        let slot = span(offset, length)?.checked_sub(1)?;
        if !offset.is_multiple_of(SLOT) || self.0 & (1 << slot) != 0 {
            return None;
        }
        self.0 |= 1 << slot;
        Some(slot)
    }
    pub fn release(&mut self, slot: u32) -> bool {
        if slot >= SLOTS || self.0 & (1 << slot) == 0 {
            return false;
        }
        self.0 &= !(1 << slot);
        true
    }
    fn writable(&self, offset: u32, length: u32) -> bool {
        span(offset, length).is_some_and(|slot| slot == 0 || self.0 & (1 << (slot - 1)) == 0)
    }
    pub fn erase(&self, region: &mut impl NorFlash, offset: u32, length: u32) -> bool {
        if !self.writable(offset, length)
            || !offset.is_multiple_of(DIRECTORY)
            || !length.is_multiple_of(DIRECTORY)
        {
            return false;
        }
        region.erase(offset, offset + length).is_ok()
    }
    pub fn write(&self, region: &mut impl NorFlash, offset: u32, data: &[u8]) -> bool {
        if data.len() > 4096
            || !offset.is_multiple_of(4)
            || !self.writable(offset, data.len() as u32)
        {
            return false;
        }
        let words = data.len() & !3;
        if words != 0 && region.write(offset, &data[..words]).is_err() {
            return false;
        }
        if words == data.len() {
            return true;
        }
        let mut tail = [0xff; 4];
        tail[..data.len() - words].copy_from_slice(&data[words..]);
        region.write(offset + words as u32, &tail).is_ok()
    }
    pub fn read(&self, region: &mut impl NorFlash, offset: u32, data: &mut [u8]) -> bool {
        span(offset, data.len() as u32).is_some() && region.read(offset, data).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use embedded_storage::nor_flash::{ErrorType, NorFlashErrorKind, ReadNorFlash};
    struct Page([u8; 4096]);
    impl ErrorType for Page {
        type Error = NorFlashErrorKind;
    }
    impl ReadNorFlash for Page {
        const READ_SIZE: usize = 1;
        fn read(&mut self, off: u32, buf: &mut [u8]) -> Result<(), Self::Error> {
            let at = off as usize % 4096;
            buf.copy_from_slice(&self.0[at..at + buf.len()]);
            Ok(())
        }
        fn capacity(&self) -> usize {
            CAPACITY as usize
        }
    }
    impl NorFlash for Page {
        const WRITE_SIZE: usize = 4;
        const ERASE_SIZE: usize = 4096;
        fn write(&mut self, off: u32, buf: &[u8]) -> Result<(), Self::Error> {
            if !buf.len().is_multiple_of(4) {
                return Err(NorFlashErrorKind::NotAligned);
            }
            let at = off as usize % 4096;
            self.0[at..at + buf.len()].copy_from_slice(buf);
            Ok(())
        }
        fn erase(&mut self, _: u32, _: u32) -> Result<(), Self::Error> {
            self.0.fill(0xff);
            Ok(())
        }
    }
    #[test]
    fn reject_aliases_out_of_bounds_and_writes_to_live_fonts() {
        let mut slots = Slots::default();
        let mut flash = Page([0; 4096]);
        assert!(slots.reserve(0, 10).is_none());
        assert!(slots.reserve(SLOT + 4, 10).is_none());
        assert!(slots.reserve(9 * SLOT, 10).is_none());
        assert!(slots.reserve(SLOT, SLOT + 1).is_none());
        assert!(!slots.erase(&mut flash, u32::MAX - 4095, 4096));
        assert!(!slots.write(&mut flash, 4096, &[8]));
        assert!(slots.erase(&mut flash, SLOT, 4096));
        assert!(slots.write(&mut flash, SLOT, b"valid"));
        assert_eq!(slots.reserve(SLOT, 5), Some(0));
        assert!(slots.reserve(SLOT, 5).is_none());
        assert!(!slots.write(&mut flash, SLOT, &[9]));
        assert!(!slots.erase(&mut flash, SLOT, 4096));
        let mut bytes = [0; 8];
        assert!(slots.read(&mut flash, SLOT, &mut bytes));
        assert_eq!(&bytes, b"valid\xff\xff\xff");
        assert!(slots.release(0));
        assert!(!slots.release(0));
        assert!(slots.write(&mut flash, SLOT, &[1, 2, 3, 4]));
    }
}
