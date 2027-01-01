#![no_std]

#[cfg(target_os = "none")]
pub use crust_application::xp_abi_version;

pub mod clock_floor;
pub mod content;
pub mod http;
pub mod ntp;
pub mod paint;
#[cfg(any(target_os = "none", feature = "tls-host"))]
pub mod pairing;
pub mod ports;
pub mod radio;
pub mod server;
pub mod socket_wait;
#[cfg(any(target_os = "none", feature = "tls-host"))]
pub mod tls;

#[cfg(target_os = "none")]
pub mod c3 {
    use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, once_lock::OnceLock};
    use esp_hal::peripherals::{BT, WIFI};
    pub type RadioPorts = crate::ports::Radios<CriticalSectionRawMutex, WIFI<'static>, BT<'static>>;
    pub static RADIO: OnceLock<RadioPorts> = OnceLock::new();

    /// The SD and download tasks borrow this device for one update. They
    /// feed the same crust_flash::update::install future. Normal settings
    /// requests never hold the device while waiting for another task.
    pub type FlashPort = embassy_sync::mutex::Mutex<
        CriticalSectionRawMutex,
        crust_flash::c3::ReaderFlash<'static, 'static>,
    >;
    pub static FLASH: OnceLock<FlashPort> = OnceLock::new();
}
