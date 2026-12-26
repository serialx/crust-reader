use super::{abi::XpEpubLeaves, app_abi::Text as XpAppText};

// PlatformIO validates the profile. Standalone Cargo builds keep every callback,
// including host oracles which change log_enabled while a test is running.
const LEVEL: i8 = match option_env!("XP_LOG_LEVEL") {
    None => 2,
    Some(value) => match value.as_bytes() {
        b"off" => -1,
        b"0" => 0,
        b"1" => 1,
        b"2" => 2,
        _ => panic!("invalid XP_LOG_LEVEL"),
    },
};

// Wire severity order in RustEpubResources.cpp is debug, error, info.
pub(crate) const fn compiled(severity: u8) -> bool {
    match severity {
        0 => LEVEL >= 2,
        1 => LEVEL >= 0,
        2 => LEVEL >= 1,
        _ => false,
    }
}

impl XpEpubLeaves {
    #[inline(always)]
    pub(crate) unsafe fn log_on(&self, severity: u8) -> u8 {
        if compiled(severity) {
            unsafe { (self.log_enabled)(severity) }
        } else {
            0
        }
    }

    #[inline(always)]
    pub(crate) unsafe fn log_line(&self, severity: u8, origin: XpAppText, text: XpAppText) {
        if compiled(severity) {
            unsafe { (self.log)(severity, origin, text) }
        }
    }
}
