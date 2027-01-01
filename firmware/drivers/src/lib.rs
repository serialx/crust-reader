#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;
pub mod capacity;
pub mod card;
pub mod console;
pub mod font;
pub mod keys;
pub mod panel;
pub mod power;
pub mod restart;
pub mod sensors;
pub use sdmmc_async as sd;
pub mod x4;

#[cfg(feature = "drive")]
pub mod drive;
#[cfg(feature = "sdmmc")]
pub mod native_sd;
#[cfg(feature = "preview")]
pub mod peripherals;
