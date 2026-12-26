#![forbid(unsafe_code)]
//! The transfer menu snapshots OPDS visibility once, including for repeated paints.
#![forbid(unsafe_code)]

use xp_core::i18n::ids::*;

#[derive(Clone, Copy)]
pub(in crate::app) struct ModeRows {
    pub(super) count: u16,
}

#[derive(Clone, Copy)]
#[repr(u8)]
pub(super) enum Mode {
    Join,
    Calibre,
    Hotspot,
    Usb,
    Opds,
}

impl Mode {
    pub(super) fn keys(self) -> [u16; 2] {
        match self {
            Self::Join => [STR_JOIN_NETWORK, STR_JOIN_DESC],
            Self::Calibre => [STR_CALIBRE_WIRELESS, STR_CALIBRE_DESC],
            Self::Hotspot => [STR_CREATE_HOTSPOT, STR_HOTSPOT_DESC],
            Self::Usb => [STR_USB_DRIVE, STR_USB_DRIVE_DESC],
            Self::Opds => [STR_OPDS_BROWSER, STR_OPDS_DESC],
        }
    }
}

impl ModeRows {
    pub(super) fn new(plugins: bool, servers: bool) -> Self {
        let opds = plugins || !servers;
        Self {
            count: 3 + u16::from(opds) + u16::from(cfg!(feature = "usb-msc")),
        }
    }

    pub(super) fn mode(self, row: usize) -> Option<Mode> {
        if row >= usize::from(self.count) {
            return None;
        }
        Some(match row {
            0 => Mode::Join,
            1 => Mode::Calibre,
            2 => Mode::Hotspot,
            _ if cfg!(feature = "usb-msc") && row + 1 == usize::from(self.count) => Mode::Usb,
            _ => Mode::Opds,
        })
    }
}
