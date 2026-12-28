#![forbid(unsafe_code)]
//! Navigation-independent edits and the order of visible settings.
use crate::ids::*;
#[derive(Clone, Copy, Default)]
pub struct QuickResume {
    pub preserve: u8,
    pub automatic: u8,
}
impl QuickResume {
    pub fn sync(
        &mut self,
        timeout: u8,
        quick_screen: bool,
        screen_changed: bool,
        timeout_changed: bool,
    ) -> u8 {
        if timeout_changed {
            self.preserve = u8::from(timeout == 1);
            self.automatic = 0;
        }
        if quick_screen {
            if timeout != 1 {
                self.automatic = u8::from(self.preserve == 0);
            } else if screen_changed && self.preserve == 0 {
                self.automatic = 1;
            }
            return 1;
        }
        if screen_changed && self.automatic != 0 && self.preserve == 0 {
            self.automatic = 0;
            return 0;
        }
        timeout
    }
}
pub fn status_value(index: u8, value: u8) -> u8 {
    if value < 3 {
        return value;
    }
    match index {
        STATUS_PROGRESS_BAR | STATUS_TITLE => 2,
        STATUS_PROGRESS_BAR_THICKNESS => 1,
        STATUS_XTC_STATUS_BAR | STATUS_CLOCK => 0,
        _ => value,
    }
}

// Categories use the settings schema's system/display/reader/controls identities.
pub fn section(category: u8, field: u8) -> u8 {
    match field {
        1 => SECTION_LIBRARY,
        2 => SECTION_DISPLAY,
        _ => match category {
            0 => SECTION_GENERAL,
            1 => SECTION_DISPLAY,
            2 => SECTION_READER,
            3 => SECTION_CONTROLS,
            _ => SECTION_COUNT,
        },
    }
}
pub fn visible(category: u8, field: u8, text_setting: u8, caps: u8, footnotes: u8) -> bool {
    section(category, field) != SECTION_COUNT
        && field != 5
        && !(field == 3 && caps & 1 != 0)
        && !(category == 2 && text_setting != 0)
        && !(field == 4 && footnotes == 0)
}
// 255 marks the shared settings rows; zero terminates each section's actions.
pub fn extra(section: u8, caps: u8, index: u8) -> u8 {
    let general = [
        ACTION_LANGUAGE,
        ACTION_KEYBOARD_LAYOUTS,
        SHARED_ROWS,
        if caps & 2 != 0 {
            ACTION_CLOCK_SETTINGS
        } else {
            ACTION_NONE
        },
        if caps & 4 == 0 {
            ACTION_CHECK_FOR_UPDATES
        } else {
            ACTION_NONE
        },
        if caps & 4 == 0 {
            ACTION_SD_FIRMWARE_UPDATE
        } else {
            ACTION_NONE
        },
        ACTION_ABOUT,
    ];
    let display = [
        SHARED_ROWS,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
    ];
    let reader = [
        ACTION_TEXT_SETTINGS,
        ACTION_DOWNLOAD_FONTS,
        SHARED_ROWS,
        ACTION_CUSTOMISE_STATUS_BAR,
        ACTION_CLEAR_CACHE,
        ACTION_NONE,
        ACTION_NONE,
    ];
    let controls = [
        if caps & 8 != 0 {
            ACTION_HOME_BUTTON
        } else {
            ACTION_NONE
        },
        ACTION_NONE,
        SHARED_ROWS,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
        ACTION_NONE,
    ];
    let library = display;
    let network = [
        SHARED_ROWS,
        ACTION_NETWORK,
        if caps & 32 != 0 {
            ACTION_BLUETOOTH
        } else {
            ACTION_NONE
        },
        ACTION_KOREADER_SYNC,
        ACTION_OPDS_BROWSER,
        ACTION_PLUGINS,
        ACTION_NONE,
    ];
    let actions = match section {
        SECTION_GENERAL => general,
        SECTION_DISPLAY => display,
        SECTION_READER => reader,
        SECTION_CONTROLS => controls,
        SECTION_LIBRARY => library,
        SECTION_NETWORK => network,
        _ => return 0,
    };
    actions
        .iter()
        .copied()
        .filter(|a| *a != 0)
        .nth(usize::from(index))
        .unwrap_or(0)
}
