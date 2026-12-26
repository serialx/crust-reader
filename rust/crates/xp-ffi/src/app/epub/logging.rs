// SAFETY(unsafe_code): The native logger reads both borrowed slices synchronously through the installed EPUB callbacks.
use super::{abi::XpEpubLeaves, app_abi::Text as XpAppText};

// The wire IDs in RustEpubResources.cpp are not in verbosity order.
// At full verbosity leave validation to the existing native callbacks.
pub(crate) const fn compiled(severity: u8) -> bool {
    if cfg!(xp_log_level = "off") {
        false
    } else if cfg!(xp_log_level = "0") {
        severity == 1 // error
    } else if cfg!(xp_log_level = "1") {
        severity == 1 || severity == 2 // error or info
    } else {
        true // includes debug (0)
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
