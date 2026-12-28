//! The external Bluetooth page still uses its native service adapter.
#[cfg(not(test))]
#[path = "ui_settings_ble.rs"]
pub(crate) mod ble;
