#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
pub mod card;
pub mod console;
pub mod keys;
pub mod power;
pub mod sensors;
pub use sdmmc_async as sd;

#[cfg(feature = "sdmmc")]
pub mod native_sd;

#[cfg(feature = "drive")]
pub mod drive;
