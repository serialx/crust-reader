#![forbid(unsafe_code)]
pub mod zones;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Screen {
    Menu,
    Timezone,
    Sync,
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

pub fn sync_input(pending: bool, back: bool, tapped: bool) -> SyncInput {
    if pending {
        SyncInput::Start
    } else if back || tapped {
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

/// Sync is committed only after a successful attempt on a live connection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SyncResult {
    Synced,
    Disconnected,
    Failed,
}
pub fn sync(connected: bool, attempt: impl FnOnce() -> bool, commit: impl FnOnce()) -> SyncResult {
    if !connected {
        return SyncResult::Disconnected;
    }
    if !attempt() {
        return SyncResult::Failed;
    }
    commit();
    SyncResult::Synced
}

/// The zone and sync rows launch children. Only the three inline edits
/// store a value in the clock menu.
pub fn edit(index: u8, value: u8) -> Option<u8> {
    use crate::ids::*;
    match index {
        CLOCK_DST => Some(((u16::from(value) + 1) % 3) as u8),
        CLOCK_FORMAT | CLOCK_SHOW_ON_HOME => Some(value.wrapping_add(1) % 2),
        _ => None,
    }
}

use crate::{ids::*, store::values::at, Settings};

#[derive(Debug, PartialEq, Eq)]
pub enum Result {
    Stay,
    Back,
    Redraw,
    Push(Screen),
}
impl Screen {
    pub fn log(self, enter: bool) -> &'static [u8] {
        match (self, enter) {
            (Screen::Menu, true) => b"Entering activity: ClockSettings",
            (Screen::Menu, false) => b"Exiting activity: ClockSettings",
            (Screen::Timezone, true) => b"Entering activity: TimezonePicker",
            (Screen::Timezone, false) => b"Exiting activity: TimezonePicker",
            (Screen::Sync, true) => b"Entering activity: ClockSync",
            (Screen::Sync, false) => b"Exiting activity: ClockSync",
        }
    }

    pub fn initial(self, active: impl FnOnce() -> u8) -> (u16, i32) {
        match self {
            Self::Menu => (5, 0),
            Self::Timezone => (u16::from(zones::COUNT), i32::from(active())),
            Self::Sync => (4, 0),
        }
    }
    pub fn activate(
        self,
        index: u16,
        settings: Settings<'_>,
        save: impl FnOnce(),
        apply: impl FnOnce(),
    ) -> Result {
        if self == Self::Timezone {
            if index >= u16::from(zones::COUNT) {
                return Result::Stay;
            }
            settings.set(at::clockTimezone, index as u8);
            save();
            apply();
            return Result::Back;
        }
        let field = match index as u8 {
            CLOCK_TIMEZONE => return Result::Push(Self::Timezone),
            CLOCK_SYNC => return Result::Push(Self::Sync),
            CLOCK_DST => at::clockDst,
            CLOCK_FORMAT => at::clockFormat,
            CLOCK_SHOW_ON_HOME => at::clockShowInHeader,
            _ => return Result::Stay,
        };
        let Some(value) = edit(index as u8, settings.get(field)) else {
            return Result::Stay;
        };
        settings.set(field, value);
        if index as u8 == CLOCK_DST {
            apply();
        }
        save();
        Result::Redraw
    }
}
impl SyncResult {
    pub fn row(self) -> i32 {
        match self {
            Self::Synced => 1,
            Self::Disconnected => 2,
            Self::Failed => 3,
        }
    }
}
