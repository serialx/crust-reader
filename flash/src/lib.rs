//! Flash services for the installed partition layout. Each service borrows
//! only its partition. The board supplies regions from the partition table.
#![no_std]
#![forbid(unsafe_code)]

mod format;
mod nvs;
mod settings;

pub use settings::{Settings, Vcom};

/// Synthetic OEM record for the emulator's X3 diagnostic at boot.
#[cfg(feature = "probe")]
pub fn fixture_screen_type(
    flash: impl embedded_storage::nor_flash::MultiwriteNorFlash,
) -> Result<()> {
    nvs::Store::open(flash)?.set(b"hw_calib", b"screenType", format::U8, &[3])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    Flash,
    Layout,
    Version,
    Corrupt,
    WrongType,
    Length,
    Full,
    AlreadySet,
}

type Result<T> = core::result::Result<T, Error>;

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;
