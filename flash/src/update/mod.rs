//! SD and network streams use exactly the same parser and installer.
//! Confirm *after* startup succeeds. A reset before confirmation lets the
//! installed rollback-enabled bootloader select the previous image.
use crate::{
    Error, Result,
    format::{SECTOR, crc, word},
};
use embedded_io_async::{Read, ReadExactError};
use embedded_storage::nor_flash::{NorFlash, ReadNorFlash};

mod image;

pub const SLOT_SIZE: usize = 0x640000;
pub const BLOCK: usize = SECTOR as usize;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    First,
    Second,
}

impl Slot {
    pub fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }

    fn selected(seq: u32) -> Self {
        if seq & 1 == 1 {
            Self::First
        } else {
            Self::Second
        }
    }
}

/// Identification used by both the preflight check and the actual write.
/// The X3 and X4 share the product's x4 image.
#[derive(Clone, Copy)]
pub struct Target {
    pub chip: u16,
    pub revision: u16,
    pub board: &'static [u8],
}

impl Target {
    pub const fn xteink(revision: u16) -> Self {
        Self {
            chip: 5,
            revision,
            board: b"x4",
        }
    }
}

/// The platform owns one flash driver. Borrow a single bounded region at a
/// time. Running comes from the bootloader's mapping, never an OTA counter.
pub trait Device {
    fn running(&self) -> Slot;
    fn target(&self) -> Target;
    fn inactive(&mut self) -> Result<impl NorFlash>;
    fn otadata(&mut self) -> Result<impl NorFlash>;
}

#[derive(Debug, PartialEq, Eq)]
pub enum UpdateError<E> {
    Source(ReadExactError<E>),
    Image(Error),
}

impl<E> From<Error> for UpdateError<E> {
    fn from(e: Error) -> Self {
        Self::Image(e)
    }
}

// esp_ota_select_entry_t. Only the little-endian sequence is covered by
// the CRC. Sector number and app slot are independent after a failed start.
const NEW: u32 = 0;
const PENDING: u32 = 1;
const VALID: u32 = 2;
const INVALID: u32 = 3;
const ABORTED: u32 = 4;

struct Selection {
    sector: u32,
    row: [u8; 32],
}

impl Selection {
    fn seq(&self) -> u32 {
        word(&self.row)
    }
    fn state(&self) -> u32 {
        word(&self.row[24..])
    }

    fn read(flash: &mut impl NorFlash, running: Slot) -> Result<Self> {
        if flash.capacity() != 2 * BLOCK {
            return Err(Error::Layout);
        }
        let mut best: Option<Self> = None;
        for sector in [0, SECTOR] {
            let mut row = [0; 32];
            flash.read(sector, &mut row).map_err(|_| Error::Flash)?;
            let candidate = Self { sector, row };
            let n = candidate.seq();
            if matches!(n, 0 | u32::MAX)
                || matches!(candidate.state(), INVALID | ABORTED)
                || word(&row[28..]) != crc(&row[..4])
            {
                continue;
            }
            if best.as_ref().is_none_or(|old| n > old.seq()) {
                best = Some(candidate);
            }
        }
        match best {
            Some(active) if Slot::selected(active.seq()) == running => Ok(active),
            // With no factory partition the installed bootloader tries app0.
            None if running == Slot::First => Ok(Self::new(0, 1, VALID)),
            _ => Err(Error::BootSelection),
        }
    }

    fn new(sector: u32, seq: u32, state: u32) -> Self {
        let mut row = [255; 32];
        row[..4].copy_from_slice(&seq.to_le_bytes());
        row[24..28].copy_from_slice(&state.to_le_bytes());
        row[28..].copy_from_slice(&crc(&seq.to_le_bytes()).to_le_bytes());
        Self { sector, row }
    }

    fn next(&self) -> Result<Self> {
        if matches!(self.state(), NEW | PENDING) {
            return Err(Error::Unconfirmed);
        }
        let seq = self
            .seq()
            .checked_add(1)
            .filter(|&n| n != u32::MAX)
            .ok_or(Error::BootSelection)?;
        Ok(Self::new(SECTOR - self.sector, seq, NEW))
    }

    fn commit(self, flash: &mut impl NorFlash) -> Result<()> {
        if flash.capacity() != 2 * BLOCK || !compatible(flash) {
            return Err(Error::Layout);
        }
        flash
            .erase(self.sector, self.sector + SECTOR)
            .map_err(|_| Error::Flash)?;
        program(flash, self.sector, &self.row)
    }
}

/// Confirm the running image once. Like ESP-IDF, preserve the other selector
/// until this write succeeds. VALID and legacy UNDEFINED need no rewrite.
pub fn confirm(device: &mut impl Device) -> Result<()> {
    let running = device.running();
    let mut flash = device.otadata()?;
    let mut active = Selection::read(&mut flash, running)?;
    if matches!(active.state(), NEW | PENDING) {
        active.row[24..28].copy_from_slice(&VALID.to_le_bytes());
        active.commit(&mut flash)?;
    }
    Ok(())
}

fn compatible<F: NorFlash>(_: &F) -> bool {
    F::ERASE_SIZE == BLOCK
        && 4usize.is_multiple_of(F::WRITE_SIZE)
        && 4usize.is_multiple_of(F::READ_SIZE)
}

fn program(flash: &mut impl NorFlash, addr: u32, bytes: &[u8]) -> Result<()> {
    flash.write(addr, bytes).map_err(|_| Error::Flash)?;
    let mut check = [0; 256];
    for (i, data) in bytes.chunks(check.len()).enumerate() {
        let offset = addr + (i * check.len()) as u32;
        flash
            .read(offset, &mut check[..data.len()])
            .map_err(|_| Error::Flash)?;
        if &check[..data.len()] != data {
            return Err(Error::Verify);
        }
    }
    Ok(())
}

/// Optional card preflight before asking the reader to confirm. Reopen the
/// file for install. The full check always runs again during the write.
pub async fn validate<R: Read>(
    target: Target,
    source: &mut R,
    size: usize,
    buffer: &mut [u8; BLOCK],
) -> core::result::Result<(), UpdateError<R::Error>> {
    image::transfer(target, source, size, buffer, |_, _| Ok(())).await?;
    Ok(())
}

/// Receive a length-delimited image. The reader must end at that length.
/// Progress is cumulative. Cancellation before the final synchronous commit
/// cannot switch slots. The first word stays erased until validation passes.
pub async fn install<R: Read>(
    device: &mut impl Device,
    source: &mut R,
    size: usize,
    buffer: &mut [u8; BLOCK],
    mut progress: impl FnMut(usize),
) -> core::result::Result<Slot, UpdateError<R::Error>> {
    let running = device.running();
    let target = device.target();
    let next = Selection::read(&mut device.otadata()?, running)?.next()?;
    {
        let mut flash = device.inactive()?;
        if flash.capacity() != SLOT_SIZE || !compatible(&flash) {
            return Err(Error::Layout.into());
        }
        let mut erased = 0;
        let first = image::transfer(target, source, size, buffer, |pos, bytes| {
            let end = pos + bytes.len();
            while erased < end {
                flash
                    .erase(erased as u32, erased as u32 + SECTOR)
                    .map_err(|_| Error::Flash)?;
                erased += BLOCK;
            }
            if pos == 0 {
                program(&mut flash, 4, &bytes[4..])?;
            } else {
                program(&mut flash, pos as u32, bytes)?;
            }
            progress(end);
            Ok(())
        })
        .await?;
        program(&mut flash, 0, &first)?;
    }
    next.commit(&mut device.otadata()?)?;
    Ok(running.other())
}

#[cfg(test)]
mod tests;
