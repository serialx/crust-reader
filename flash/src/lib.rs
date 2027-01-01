//! Flash services for the installed partition layout. Each service borrows
//! only its partition. The board supplies regions from the partition table.
#![no_std]
#![forbid(unsafe_code)]

mod format;
mod nvs;
mod settings;

pub use settings::{Settings, Vcom};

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
