#![forbid(unsafe_code)]
//! Translate menu choices to the oriented list and the existing settings fields.
use crate::settings::{
    clock::Screen,
    ids::*,
    menu::{status, Change, Menu},
    state,
    store::values::{at, Field as Setting},
    Settings,
};
use xp_ui::settings::{ids::*, protocol};
pub fn menu_id(menu: Menu) -> u8 {
    match menu {
        Menu::Home => protocol::HOME_BUTTON,
        Menu::Status => protocol::STATUS_BAR,
        Menu::Language => protocol::LANGUAGE,
        Menu::About => protocol::ABOUT,
    }
}
pub fn clock_id(screen: Screen) -> u8 {
    match screen {
        Screen::Menu => protocol::CLOCK,
        Screen::Timezone => protocol::TIMEZONE,
        Screen::Sync => protocol::SYNC,
    }
}
pub const GESTURE_FIELDS: [Setting; 3] = [
    at::homeButtonTapAction,
    at::homeButtonDoubleTapAction,
    at::homeButtonLongPressAction,
];
pub const STATUS_FIELDS: [Setting; 8] = [
    at::statusBarChapterPageCount,
    at::statusBarBookProgressPercentage,
    at::statusBarProgressBar,
    at::statusBarProgressBarThickness,
    at::statusBarTitle,
    at::statusBarBattery,
    at::xtcStatusBarMode,
    at::statusBarClock,
];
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

pub fn normalize(settings: Settings<'_>) {
    // Include the hidden clock row. Normalization alone does not save.
    for (i, field) in STATUS_FIELDS.into_iter().enumerate() {
        settings.set(field, state::status_value(i as u8, settings.get(field)));
    }
}

pub enum Selection {
    Saved,
    Picker {
        title: u16,
        options: &'static [u16],
        current: usize,
    },
    Idle,
}

pub fn activate_status(settings: Settings<'_>, index: usize, save: impl FnOnce()) -> Selection {
    let field = STATUS_FIELDS[index];
    match status(index as u8, settings.get(field)) {
        Some(Change::Save(value)) => {
            settings.set(field, value);
            save();
            Selection::Saved
        }
        Some(Change::Picker(current)) => match status_options(index as u8) {
            Some(options) => Selection::Picker {
                title: STATUS_ROWS[index],
                options,
                current: usize::from(current),
            },
            None => Selection::Idle,
        },
        None => Selection::Idle,
    }
}

pub fn choose(settings: Settings<'_>, menu: Menu, index: usize, choice: i32, save: impl FnOnce()) {
    let field = match menu {
        Menu::Home if (choice as usize) < ACTIONS.len() => GESTURE_FIELDS.get(index),
        Menu::Status if (0..3).contains(&choice) => STATUS_FIELDS.get(index),
        _ => None,
    };
    if let Some(&field) = field {
        settings.set(field, choice as u8);
        save();
    }
}
/// The labels of the ACTION_ constants.
pub const ACTION_LABELS: [u16; ACTION_ABOUT as usize + 1] = [
    STR_NONE_OPT,
    STR_REMAP_FRONT_BUTTONS,
    STR_CUSTOMISE_STATUS_BAR,
    STR_CLOCK,
    STR_KOREADER_SYNC,
    STR_OPDS_SERVERS,
    STR_WIFI_NETWORKS,
    STR_BT_PAGE_TURNER,
    STR_CLEAR_READING_CACHE,
    STR_CHECK_UPDATES,
    STR_SD_FIRMWARE_UPDATE,
    STR_LANGUAGE,
    STR_MANAGE_FONTS,
    STR_TEXT_SETTINGS,
    STR_PLUGINS,
    STR_KEYBOARD_LAYOUTS,
    STR_HOME_BUTTON,
    STR_ABOUT,
];
/// The titles of the sections.
pub const TITLES: [u16; SECTION_COUNT as usize] = [
    STR_SETTINGS_GENERAL,
    STR_CAT_DISPLAY,
    STR_CAT_READER,
    STR_CAT_CONTROLS,
    STR_LIBRARY,
    STR_SETTINGS_NETWORK,
];
