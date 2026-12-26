#![forbid(unsafe_code)]
//! Fixed child menus use the same persisted indices as the Settings schema.
use super::protocol::*;
use xp_core::i18n::ids::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Menu {
    Home = HOME_BUTTON,
    Status = STATUS_BAR,
    Language = LANGUAGE,
    About = ABOUT,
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
pub const GESTURES: [u16; 3] = [
    STR_HOME_BUTTON_TAP,
    STR_HOME_BUTTON_DOUBLE_TAP,
    STR_HOME_BUTTON_LONG_PRESS,
];
pub const ACTIONS: [u16; 13] = [
    STR_HOME_SHORTCUT,
    STR_IGNORE,
    STR_PAGE_TURN,
    STR_FORCE_REFRESH,
    STR_FOOTNOTES,
    STR_CONFIRM,
    STR_KOSYNC,
    STR_BOOKMARK_OPTION,
    STR_DICTIONARY,
    STR_READER_MENU,
    STR_TOGGLE_FRONTLIGHT,
    STR_SAVE_CLIPPING,
    STR_BROWSE_FILES,
];

pub fn home_index(value: u8) -> usize {
    if usize::from(value) < ACTIONS.len() {
        value.into()
    } else {
        0
    }
}
pub const STATUS_ROWS: [u16; 8] = [
    STR_CHAPTER_PAGE_COUNT,
    STR_BOOK_PROGRESS_PERCENTAGE,
    STR_PROGRESS_BAR,
    STR_PROGRESS_BAR_THICKNESS,
    STR_TITLE,
    STR_BATTERY,
    STR_XTC_STATUS_BAR,
    STR_CLOCK,
];

pub fn status_options(index: u8) -> Option<&'static [u16; 3]> {
    match index {
        STATUS_PROGRESS_BAR | STATUS_TITLE => Some(&[STR_BOOK, STR_CHAPTER, STR_HIDE]),
        STATUS_PROGRESS_BAR_THICKNESS => Some(&[
            STR_PROGRESS_BAR_THIN,
            STR_PROGRESS_BAR_MEDIUM,
            STR_PROGRESS_BAR_THICK,
        ]),
        STATUS_XTC_STATUS_BAR => Some(&[STR_HIDE, STR_BOTTOM, STR_TOP]),
        STATUS_CLOCK => Some(&[STR_HIDE, STR_DIR_RIGHT, STR_DIR_LEFT]),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::state;
    #[test]
    fn labels_and_edits_agree_even_for_corrupt_values() {
        for v in 0..=u8::MAX {
            assert_eq!(home_index(v), if v < 13 { usize::from(v) } else { 0 });
            for index in 0..8u8 {
                let value = state::status_value(index, v);
                let e = state::menu_edit(STATUS_BAR, index.into(), value);
                if let Some(options) = status_options(index) {
                    assert!(usize::from(value) < options.len());
                    assert_eq!(
                        e.kind,
                        if index == STATUS_CLOCK {
                            SAVE_VALUE
                        } else {
                            POPUP
                        }
                    );
                } else {
                    assert_eq!(value, v);
                    assert_eq!(e.kind, SAVE_VALUE);
                }
            }
        }
    }
    #[test]
    fn capacity_rounding() {
        for (n, s) in [
            (0, "0 MB"),
            (1 << 19, "1 MB"),
            ((1 << 30) - 1, "1024 MB"),
            (1 << 30, "1.0 GB"),
            (29 << 29, "14.5 GB"),
        ] {
            let b = storage(n);
            assert_eq!(
                core::ffi::CStr::from_bytes_until_nul(&b)
                    .unwrap()
                    .to_bytes(),
                s.as_bytes()
            );
        }
    }
}
