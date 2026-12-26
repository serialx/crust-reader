#![forbid(unsafe_code)]
pub mod zones;

use super::protocol::{CLOCK, SYNC, TIMEZONE};
use crate::model::BACK;

#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Screen {
    Menu = CLOCK,
    Timezone = TIMEZONE,
    Sync = SYNC,
}

impl Screen {
    pub fn commands(self) -> u16 {
        match self {
            Self::Menu => 24,
            Self::Timezone => 48,
            Self::Sync => 8,
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum SyncInput {
    Start,
    Back,
    Idle,
}

pub fn sync_input(pending: bool, pressed: u32, tapped: bool) -> SyncInput {
    if pending {
        SyncInput::Start
    } else if pressed & BACK != 0 || tapped {
        SyncInput::Back
    } else {
        SyncInput::Idle
    }
}

/// Standard offset only. The picker never folds in daylight saving.
pub fn offset(quarters: i16) -> [u8; 10] {
    let mut out = *b"UTC\0\0\0\0\0\0\0";
    if quarters == 0 {
        return out;
    }
    out[3] = if quarters < 0 { b'-' } else { b'+' };
    let q = quarters.unsigned_abs() as u8;
    let h = q / 4;
    let m = q % 4 * 15;
    let i = if h >= 10 {
        out[4] = b'0' + h / 10;
        5
    } else {
        4
    };
    out[i] = b'0' + h % 10;
    out[i + 1] = b':';
    out[i + 2] = b'0' + m / 10;
    out[i + 3] = b'0' + m % 10;
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::CONFIRM;
    use core::ffi::CStr;
    #[test]
    fn sync_waits_for_paint_before_accepting_back_or_tap() {
        for pressed in [0, BACK, CONFIRM, BACK | CONFIRM] {
            for tap in [true, false] {
                assert_eq!(sync_input(true, pressed, tap), SyncInput::Start);
                let expected = if tap || pressed & BACK != 0 {
                    SyncInput::Back
                } else {
                    SyncInput::Idle
                };
                assert_eq!(sync_input(false, pressed, tap), expected);
            }
        }
    }

    #[test]
    fn every_standard_offset_fits_with_a_terminator() {
        extern crate std;
        for q in -48i16..=56 {
            let value = offset(q);
            let s = CStr::from_bytes_until_nul(&value)
                .unwrap()
                .to_str()
                .unwrap();
            if q == 0 {
                assert_eq!(s, "UTC");
                continue;
            }
            let sign = if q < 0 { '-' } else { '+' };
            let n = q.abs();
            assert_eq!(s, std::format!("UTC{sign}{}:{:02}", n / 4, n % 4 * 15));
        }
    }
}
