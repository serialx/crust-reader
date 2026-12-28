#![forbid(unsafe_code)]
//! Fixed menus use the same persisted indices as the Settings schema.
use crate::ids::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Menu {
    Home,
    Status,
    Language,
    About,
}
impl Menu {
    pub fn commands(self) -> u16 {
        match self {
            Self::Home => 16,
            Self::Status => 32,
            Self::Language | Self::About => 48,
        }
    }
    pub fn log(self, enter: bool) -> &'static [u8] {
        match (self, enter) {
            (Self::Home, true) => b"Entering activity: HomeButtonSettings",
            (Self::Home, false) => b"Exiting activity: HomeButtonSettings",
            (Self::Status, true) => b"Entering activity: StatusBarSettings",
            (Self::Status, false) => b"Exiting activity: StatusBarSettings",
            (Self::Language, true) => b"Entering activity: LanguageSelect",
            (Self::Language, false) => b"Exiting activity: LanguageSelect",
            (Self::About, true) => b"Entering activity: About",
            (Self::About, false) => b"Exiting activity: About",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    Save(u8),
    Picker(u8),
}

pub fn status(index: u8, value: u8) -> Option<Change> {
    match index {
        STATUS_CHAPTER_PAGE_COUNT | STATUS_BOOK_PROGRESS_PERCENTAGE | STATUS_BATTERY => {
            Some(Change::Save(value.wrapping_add(1) % 2))
        }
        STATUS_CLOCK => Some(Change::Save(((u16::from(value) + 1) % 3) as u8)),
        STATUS_PROGRESS_BAR
        | STATUS_PROGRESS_BAR_THICKNESS
        | STATUS_TITLE
        | STATUS_XTC_STATUS_BAR => Some(Change::Picker(value)),
        _ => None,
    }
}

// Keep the original unsigned MiB/GiB rounding, including the carry to 1.0.
pub fn storage(bytes: u64) -> [u8; 24] {
    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;
    let mut out = [0; 24];
    let mut at = 0;
    if bytes >= GIB {
        let tenths = bytes.wrapping_mul(10).wrapping_add(GIB / 2) / GIB;
        number(&mut out, &mut at, (tenths / 10) as u32);
        out[at] = b'.';
        out[at + 1] = b'0' + (tenths % 10) as u8;
        out[at + 2..at + 5].copy_from_slice(b" GB");
    } else {
        number(&mut out, &mut at, ((bytes + MIB / 2) / MIB) as u32);
        out[at..at + 3].copy_from_slice(b" MB");
    }
    out
}
fn number(buf: &mut [u8], at: &mut usize, mut n: u32) {
    let start = *at;
    loop {
        buf[*at] = b'0' + (n % 10) as u8;
        *at += 1;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    buf[start..*at].reverse();
}
