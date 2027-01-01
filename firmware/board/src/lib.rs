#![no_std]

#[cfg(target_os = "none")]
pub use crust_application::xp_abi_version;

pub mod clock_floor;
pub mod content;
pub mod http;
pub mod ports;
pub mod radio;

#[cfg(target_os = "none")]
pub mod c3 {
    use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock};
    use esp_hal::peripherals::{BT, WIFI};
    pub type RadioPorts = crate::ports::Radios<CriticalSectionRawMutex, WIFI<'static>, BT<'static>>;
    pub static RADIO: OnceLock<RadioPorts> = OnceLock::new();
}
