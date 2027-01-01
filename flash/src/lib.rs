//! Flash services for the installed partition layout. Each service borrows
//! only its partition. The board supplies regions from the partition table.
#![no_std]
#![forbid(unsafe_code)]

#[cfg(all(feature = "c3", target_arch = "riscv32"))]
pub mod c3;
mod format;
mod nvs;
mod settings;
pub mod update;

pub use settings::{Settings, Vcom};

#[cfg(feature = "sector-test")]
pub use nvs::test_entry;

/// Synthetic OEM record for the emulator's X3 diagnostic at boot.
#[cfg(feature = "probe")]
pub fn fixture_screen_type(
    settings: &mut Settings<impl embedded_storage::nor_flash::MultiwriteNorFlash>,
) -> Result<()> {
    nvs::Store::open(&mut settings.0)?.set(b"hw_calib", b"screenType", format::U8, &[3])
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
    BootSelection,
    Unconfirmed,
    Magic,
    Chip,
    Board,
    Segments,
    Checksum,
    Digest,
    Verify,
}

type Result<T> = core::result::Result<T, Error>;

#[cfg(test)]
extern crate std;

#[cfg(test)]
mod tests;

// The installed Picco layout has a factory recovery slot in place of OTA1.
#[cfg(all(feature = "adapter", target_os = "none"))]
#[path = "preview.rs"]
pub mod c3;
