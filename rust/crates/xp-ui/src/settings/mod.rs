#![deny(unsafe_code)]
mod abi;
pub use xp_core::i18n::ids;
pub mod actions;
pub mod ble;
pub mod buttons;
pub mod clock;
pub mod hits;
pub mod menu;
pub mod protocol;
pub mod root;
pub mod settings_ffi;
pub mod state;
pub mod table;
#[cfg(test)]
mod tests;
pub mod view;

#[cfg(test)]
mod subtitle_tests;

pub mod section;
