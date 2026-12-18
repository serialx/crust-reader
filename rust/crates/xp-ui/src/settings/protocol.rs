// Private settings ABI identities, mirrored by xp_ui_settings.h.
pub const SMALL_LABELS_ON_TOUCH: u8 = 4;
const _: () = assert!(SMALL_LABELS_ON_TOUCH == 4);
pub const ROOT: u8 = 0;
pub const SECTION: u8 = 1;
pub const ABOUT: u8 = 2;
pub const BLE: u8 = 3;
pub const REMAP: u8 = 4;
pub const CLOCK: u8 = 5;
pub const SYNC: u8 = 6;
pub const HOME_BUTTON: u8 = 7;
pub const LAYOUTS: u8 = 8;
pub const LANGUAGE: u8 = 9;
pub const STATUS_BAR: u8 = 10;
pub const TIMEZONE: u8 = 11;
pub const RESET: u8 = 4;
pub const COMMIT: u8 = 5;
pub const SAVE_VALUE: u8 = 6;
pub const POPUP: u8 = 7;
pub const OPEN: u8 = 8;
pub const ACTION_NONE: u8 = 0;
pub const ACTION_REMAP_FRONT_BUTTONS: u8 = 1;
pub const ACTION_CUSTOMISE_STATUS_BAR: u8 = 2;
pub const ACTION_CLOCK_SETTINGS: u8 = 3;
pub const ACTION_KOREADER_SYNC: u8 = 4;
pub const ACTION_OPDS_BROWSER: u8 = 5;
pub const ACTION_NETWORK: u8 = 6;
pub const ACTION_BLUETOOTH: u8 = 7;
pub const ACTION_CLEAR_CACHE: u8 = 8;
pub const ACTION_CHECK_FOR_UPDATES: u8 = 9;
pub const ACTION_SD_FIRMWARE_UPDATE: u8 = 10;
pub const ACTION_LANGUAGE: u8 = 11;
pub const ACTION_DOWNLOAD_FONTS: u8 = 12;
pub const ACTION_TEXT_SETTINGS: u8 = 13;
pub const ACTION_PLUGINS: u8 = 14;
pub const ACTION_KEYBOARD_LAYOUTS: u8 = 15;
pub const ACTION_HOME_BUTTON: u8 = 16;
pub const ACTION_ABOUT: u8 = 17;
pub const CLOCK_TIMEZONE: u8 = 0;
pub const CLOCK_DST: u8 = 1;
pub const CLOCK_FORMAT: u8 = 2;
pub const CLOCK_SHOW_ON_HOME: u8 = 3;
pub const CLOCK_SYNC: u8 = 4;
pub const STATUS_CHAPTER_PAGE_COUNT: u8 = 0;
pub const STATUS_BOOK_PROGRESS_PERCENTAGE: u8 = 1;
pub const STATUS_PROGRESS_BAR: u8 = 2;
pub const STATUS_PROGRESS_BAR_THICKNESS: u8 = 3;
pub const STATUS_TITLE: u8 = 4;
pub const STATUS_BATTERY: u8 = 5;
pub const STATUS_XTC_STATUS_BAR: u8 = 6;
pub const STATUS_CLOCK: u8 = 7;
pub const BLE_VIEW_MENU: u8 = 0;
pub const BLE_VIEW_SCAN: u8 = 1;
pub const BLE_VIEW_PAIRED: u8 = 2;
pub const BLE_VIEW_MAPPING: u8 = 3;
pub const BLE_VISIT: u8 = 0;
pub const BLE_ACTIVATE: u8 = 1;
pub const BLE_CLEAR: u8 = 2;
pub const BLE_BACK: u8 = 3;
pub const BLE_SHOW: u8 = 4;
pub const BLE_POLL: u8 = 5;
pub const BLE_CHECK_STATUS: u8 = 6;
#[repr(u8)]
pub enum BleUpdate {
    Idle,
    Repaint,
    Finish,
    Reset,
    RepaintThenCheck,
    OpenMenu,
    OpenScan,
    OpenPaired,
    OpenMapping,
}
pub const BLE_EVENT_DISCONNECTED: u8 = 0;
pub const BLE_EVENT_PRESS: u8 = 1;
pub const BLE_EVENT_RELEASE: u8 = 2;
pub const BLE_EVENT_REST: u8 = 3;
pub const BLE_EVENT_TICK: u8 = 4;
pub const BLE_EVENT_SAVE_FAILED: u8 = 5;
pub const BLE_EVENT_SAVED: u8 = 6;
pub const BLE_EFFECT_TOGGLE: u8 = 10;
pub const BLE_EFFECT_SCAN: u8 = 11;
pub const BLE_EFFECT_SHOW: u8 = 12;
pub const BLE_EFFECT_PAIR: u8 = 13;
pub const BLE_EFFECT_FORGET: u8 = 14;
pub const BLE_EFFECT_LEARN: u8 = 15;
pub const SECTION_GENERAL: u8 = 0;
pub const SECTION_DISPLAY: u8 = 1;
pub const SECTION_READER: u8 = 2;
pub const SECTION_CONTROLS: u8 = 3;
pub const SECTION_LIBRARY: u8 = 4;
pub const SECTION_NETWORK: u8 = 5;
pub const SECTION_COUNT: u8 = 6;
pub const SHARED_ROWS: u8 = 255;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn c_header_identities() {
        let header = include_str!("../../../xp-ffi/include/xp_ui_settings.h");
        let identities = [
            ("XP_UI_SETTINGS_ROOT", ROOT),
            ("XP_UI_SETTINGS_SECTION", SECTION),
            ("XP_UI_SETTINGS_ABOUT", ABOUT),
            ("XP_UI_SETTINGS_BLE", BLE),
            ("XP_UI_SETTINGS_REMAP", REMAP),
            ("XP_UI_SETTINGS_CLOCK", CLOCK),
            ("XP_UI_SETTINGS_SYNC", SYNC),
            ("XP_UI_SETTINGS_HOME_BUTTON", HOME_BUTTON),
            ("XP_UI_SETTINGS_LAYOUTS", LAYOUTS),
            ("XP_UI_SETTINGS_LANGUAGE", LANGUAGE),
            ("XP_UI_SETTINGS_STATUS_BAR", STATUS_BAR),
            ("XP_UI_SETTINGS_TIMEZONE", TIMEZONE),
            ("XP_UI_SETTINGS_RESET", RESET),
            ("XP_UI_SETTINGS_COMMIT", COMMIT),
            ("XP_UI_SETTINGS_SAVE_VALUE", SAVE_VALUE),
            ("XP_UI_SETTINGS_POPUP", POPUP),
            ("XP_UI_SETTINGS_OPEN", OPEN),
            ("XP_UI_SETTINGS_ACTION_NONE", ACTION_NONE),
            (
                "XP_UI_SETTINGS_ACTION_REMAP_FRONT_BUTTONS",
                ACTION_REMAP_FRONT_BUTTONS,
            ),
            (
                "XP_UI_SETTINGS_ACTION_CUSTOMISE_STATUS_BAR",
                ACTION_CUSTOMISE_STATUS_BAR,
            ),
            (
                "XP_UI_SETTINGS_ACTION_CLOCK_SETTINGS",
                ACTION_CLOCK_SETTINGS,
            ),
            ("XP_UI_SETTINGS_ACTION_KOREADER_SYNC", ACTION_KOREADER_SYNC),
            ("XP_UI_SETTINGS_ACTION_OPDS_BROWSER", ACTION_OPDS_BROWSER),
            ("XP_UI_SETTINGS_ACTION_NETWORK", ACTION_NETWORK),
            ("XP_UI_SETTINGS_ACTION_BLUETOOTH", ACTION_BLUETOOTH),
            ("XP_UI_SETTINGS_ACTION_CLEAR_CACHE", ACTION_CLEAR_CACHE),
            (
                "XP_UI_SETTINGS_ACTION_CHECK_FOR_UPDATES",
                ACTION_CHECK_FOR_UPDATES,
            ),
            (
                "XP_UI_SETTINGS_ACTION_SD_FIRMWARE_UPDATE",
                ACTION_SD_FIRMWARE_UPDATE,
            ),
            ("XP_UI_SETTINGS_ACTION_LANGUAGE", ACTION_LANGUAGE),
            (
                "XP_UI_SETTINGS_ACTION_DOWNLOAD_FONTS",
                ACTION_DOWNLOAD_FONTS,
            ),
            ("XP_UI_SETTINGS_ACTION_TEXT_SETTINGS", ACTION_TEXT_SETTINGS),
            ("XP_UI_SETTINGS_ACTION_PLUGINS", ACTION_PLUGINS),
            (
                "XP_UI_SETTINGS_ACTION_KEYBOARD_LAYOUTS",
                ACTION_KEYBOARD_LAYOUTS,
            ),
            ("XP_UI_SETTINGS_ACTION_HOME_BUTTON", ACTION_HOME_BUTTON),
            ("XP_UI_SETTINGS_ACTION_ABOUT", ACTION_ABOUT),
            ("XP_UI_SETTINGS_CLOCK_TIMEZONE", CLOCK_TIMEZONE),
            ("XP_UI_SETTINGS_CLOCK_DST", CLOCK_DST),
            ("XP_UI_SETTINGS_CLOCK_FORMAT", CLOCK_FORMAT),
            ("XP_UI_SETTINGS_CLOCK_SHOW_ON_HOME", CLOCK_SHOW_ON_HOME),
            ("XP_UI_SETTINGS_CLOCK_SYNC", CLOCK_SYNC),
            (
                "XP_UI_SETTINGS_STATUS_CHAPTER_PAGE_COUNT",
                STATUS_CHAPTER_PAGE_COUNT,
            ),
            (
                "XP_UI_SETTINGS_STATUS_BOOK_PROGRESS_PERCENTAGE",
                STATUS_BOOK_PROGRESS_PERCENTAGE,
            ),
            ("XP_UI_SETTINGS_STATUS_PROGRESS_BAR", STATUS_PROGRESS_BAR),
            (
                "XP_UI_SETTINGS_STATUS_PROGRESS_BAR_THICKNESS",
                STATUS_PROGRESS_BAR_THICKNESS,
            ),
            ("XP_UI_SETTINGS_STATUS_TITLE", STATUS_TITLE),
            ("XP_UI_SETTINGS_STATUS_BATTERY", STATUS_BATTERY),
            (
                "XP_UI_SETTINGS_STATUS_XTC_STATUS_BAR",
                STATUS_XTC_STATUS_BAR,
            ),
            ("XP_UI_SETTINGS_STATUS_CLOCK", STATUS_CLOCK),
            ("XP_UI_SETTINGS_BLE_VIEW_MENU", BLE_VIEW_MENU),
            ("XP_UI_SETTINGS_BLE_VIEW_SCAN", BLE_VIEW_SCAN),
            ("XP_UI_SETTINGS_BLE_VIEW_PAIRED", BLE_VIEW_PAIRED),
            ("XP_UI_SETTINGS_BLE_VIEW_MAPPING", BLE_VIEW_MAPPING),
            ("XP_BLE_VISIT", BLE_VISIT),
            ("XP_BLE_ACTIVATE", BLE_ACTIVATE),
            ("XP_BLE_CLEAR", BLE_CLEAR),
            ("XP_BLE_BACK", BLE_BACK),
            ("XP_BLE_SHOW", BLE_SHOW),
            ("XP_BLE_POLL", BLE_POLL),
            ("XP_BLE_CHECK_STATUS", BLE_CHECK_STATUS),
            ("XP_BLE_IDLE", BleUpdate::Idle as u8),
            ("XP_BLE_REPAINT", BleUpdate::Repaint as u8),
            ("XP_BLE_FINISH", BleUpdate::Finish as u8),
            ("XP_BLE_RESET", BleUpdate::Reset as u8),
            (
                "XP_BLE_REPAINT_THEN_CHECK",
                BleUpdate::RepaintThenCheck as u8,
            ),
            ("XP_BLE_OPEN_MENU", BleUpdate::OpenMenu as u8),
            ("XP_BLE_OPEN_SCAN", BleUpdate::OpenScan as u8),
            ("XP_BLE_OPEN_PAIRED", BleUpdate::OpenPaired as u8),
            ("XP_BLE_OPEN_MAPPING", BleUpdate::OpenMapping as u8),
            ("XP_UI_SETTINGS_SECTION_GENERAL", SECTION_GENERAL),
            ("XP_UI_SETTINGS_SECTION_DISPLAY", SECTION_DISPLAY),
            ("XP_UI_SETTINGS_SECTION_READER", SECTION_READER),
            ("XP_UI_SETTINGS_SECTION_CONTROLS", SECTION_CONTROLS),
            ("XP_UI_SETTINGS_SECTION_LIBRARY", SECTION_LIBRARY),
            ("XP_UI_SETTINGS_SECTION_NETWORK", SECTION_NETWORK),
            ("XP_UI_SETTINGS_SECTION_COUNT", SECTION_COUNT),
            ("XP_UI_SETTINGS_SHARED_ROWS", SHARED_ROWS),
        ];
        for (name, value) in identities {
            let tail = header.split(name).nth(1).unwrap().trim_start();
            let number = tail
                .strip_prefix('=')
                .unwrap()
                .trim_start()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .unwrap();
            assert_eq!(number.parse::<u8>().unwrap(), value, "{name}");
        }
    }
}
