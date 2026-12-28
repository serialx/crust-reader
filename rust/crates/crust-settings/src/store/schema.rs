#![forbid(unsafe_code)]
//! The list of all settings. Loading and saving settings.json, the settings
//! screens and the settings web page all walk this one table. The order is the
//! order of the keys in the file and of the rows on the screens.
//!
//! Stored numbers never change their meaning. The labels of a choice are in the
//! order of the stored number, except on the web page and the screens for a
//! [Kind::Coded] row, which leaves out the choices that a board does not have.
use super::labels::{Message, Message::*};
use super::values::{at::*, Field, Read, NOWHERE};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Group {
    Root,
    Power,
    Front,
    Side,
    Touch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Control {
    Other,
    Power,
    Front,
    Side,
    Touch,
    LongPress,
    LongPressMenu,
}

#[derive(Clone, Copy)]
pub struct Descriptor {
    pub category: u8,
    pub field: u8,
    pub text: bool,
    pub control: Control,
    pub theme: bool,
}

pub const ACTIONS: [Message; 13] = [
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

/// The index of one bit in [Board].
pub type Fact = u8;
/// Platform capabilities in board sample order.
pub mod fact {
    use super::Fact;
    pub const TOUCH: Fact = 0;
    pub const HOME_KEY: Fact = 1;
    pub const DOUBLE_CLICK: Fact = 2;
    pub const FADING_FIX: Fact = 3;
    pub const COVER_GRID: Fact = 4;
    pub const EEGO_A4: Fact = 5;
    pub const LIGHT_BUILD: Fact = 6;
    pub const WARM_BUILD: Fact = 7;
    pub const HAPTIC_BUILD: Fact = 8;
    pub const VECTOR_BUILD: Fact = 9;
    pub const SLIDE_BUILD: Fact = 10;
    pub const FRONT_KEYS: Fact = 11;
    pub const DOUBLE_IS_LIGHT: Fact = 12;
    pub const LIGHT: Fact = 13;
    pub const WARM_LIGHT: Fact = 14;
    pub const SLIDE_SWITCH: Fact = 15;
    pub const TILT: Fact = 16;
    pub const CLOCK: Fact = 17;
    /// The number of facts that C++ supplies. The ones below follow from them.
    pub const NATIVE: Fact = 18;
    pub const ALWAYS: Fact = 18;
    pub const NEVER: Fact = 19;
    pub const NO_TOUCH: Fact = 20;
    /// Touch boards without a button for the reader shortcuts.
    pub const READER_KEYS: Fact = 21;
    pub const WARM_LIGHT_ON: Fact = 22;
    // The slide switch owns the state of the feature it is set to.
    pub const LIGHT_FREE: Fact = 23;
    pub const NIGHT_FREE: Fact = 24;
    pub const TOUCH_FREE: Fact = 25;
    pub const DICTIONARIES: Fact = 26;
}
use fact::*;

/// What this board has, sampled once for each load, save, screen or request.
#[derive(Clone, Copy)]
pub struct Board(u32);
impl Board {
    pub fn sample(probes: [bool; NATIVE as usize], slide_action: u8, dictionaries: bool) -> Self {
        let bits = probes
            .into_iter()
            .rev()
            .fold(0, |bits, present| (bits << 1) | u32::from(present));
        Self::new(bits, slide_action, dictionaries)
    }

    /// `slide_action` is the live setting: it decides which rows the slide
    /// switch hides.
    pub const fn new(native: u32, slide_action: u8, dictionaries: bool) -> Self {
        const fn bit(set: bool, fact: Fact) -> u32 {
            (set as u32) << fact
        }
        let b = Self(native & ((1 << NATIVE) - 1));
        let owned = b.has(SLIDE_SWITCH);
        Self(
            b.0 | bit(true, ALWAYS)
                | bit(!b.has(TOUCH), NO_TOUCH)
                | bit(
                    b.has(TOUCH) && (!b.has(HOME_KEY) || b.has(EEGO_A4)),
                    READER_KEYS,
                )
                | bit(b.has(LIGHT) && b.has(WARM_LIGHT), WARM_LIGHT_ON)
                | bit(b.has(LIGHT) && !(owned && slide_action == 0), LIGHT_FREE)
                | bit(!(owned && slide_action == 1), NIGHT_FREE)
                | bit(!(owned && slide_action == 2), TOUCH_FREE)
                | bit(dictionaries, DICTIONARIES),
        )
    }
    pub const fn has(self, fact: Fact) -> bool {
        self.0 >> fact & 1 != 0
    }
    /// The facts that decide the rows of the extra menu.
    pub const fn caps(self) -> u8 {
        !self.has(FADING_FIX) as u8
            | (self.has(CLOCK) as u8) << 1
            | (self.has(SLIDE_BUILD) as u8) << 2
            | (self.has(HOME_KEY) as u8) << 3
            | ((self.has(TOUCH) || !self.has(FRONT_KEYS)) as u8) << 4
    }
}

/// Choices that depend on the board. The stored number is the index here.
pub struct Coded {
    choices: &'static [(Message, Fact)],
    /// Shown for a stored number that this board does not offer.
    missing: u8,
}

#[derive(Clone, Copy)]
pub enum Kind {
    Toggle,
    Choice(&'static [Message]),
    /// The last theme needs the memory for the cover grid.
    Theme(&'static [Message]),
    Coded(&'static Coded),
    Range(u8, u8, u8),
    /// Text in the record with its capacity, which includes the final NUL.
    Text(u8),
    /// The reader font: the built-in family and those on the card.
    Family,
    /// The point sizes of the selected family.
    Size,
    /// The folders below /dictionaries.
    Dictionary,
    // Reading progress sync keeps its values in its own store. Only the web
    // page shows these rows. True for a value that is never sent back.
    SyncText(bool),
    SyncChoice(&'static [Message]),
}

pub struct Row {
    pub key: super::Key,
    pub kind: Kind,
    pub name: Message,
    /// The group on the web page and the section on the device.
    pub group: Message,
    pub at: Field,
    /// The board has this setting: its key is loaded and saved.
    when: Fact,
    /// The screens and the web page show it.
    show: Fact,
    /// The web page shows it.
    web: Fact,
    /// Part of Text Settings, so the Reader section leaves it out.
    pub text: bool,
    /// Rows that the sections place or edit in a special way.
    pub area: u8,
    pub control: Control,
}

const fn row(key: super::Key, name: Message, group: Message, at: Field, kind: Kind) -> Row {
    Row {
        key,
        kind,
        name,
        group,
        at,
        when: ALWAYS,
        show: ALWAYS,
        web: ALWAYS,
        text: false,
        area: 0,
        control: Control::Other,
    }
}
impl Row {
    const fn when(mut self, fact: Fact) -> Self {
        self.when = fact;
        self
    }
    const fn show(mut self, fact: Fact) -> Self {
        self.show = fact;
        self
    }
    const fn web(mut self, fact: Fact) -> Self {
        self.web = fact;
        self
    }
    const fn text(mut self) -> Self {
        self.text = true;
        self
    }
    const fn area(mut self, area: u8) -> Self {
        self.area = area;
        self
    }
    const fn control(mut self, control: Control) -> Self {
        self.control = control;
        self
    }

    /// Load and save copy this row. The others have rules of their own.
    pub fn stored(&self, board: Board) -> bool {
        board.has(self.when)
            && matches!(
                self.kind,
                Kind::Toggle
                    | Kind::Choice(_)
                    | Kind::Theme(_)
                    | Kind::Range(..)
                    | Kind::Text(_)
                    | Kind::Family
            )
    }
    /// This board can show the row. Probes have not run when settings load, so
    /// only the screens and the web page may ask.
    pub fn shown(&self, board: Board) -> bool {
        board.has(self.when) && board.has(self.show)
    }
    pub fn on_web(&self, board: Board) -> bool {
        self.shown(board) && board.has(self.web)
    }
    pub fn on_screens(&self, board: Board) -> bool {
        self.shown(board) && !matches!(self.kind, Kind::SyncText(_) | Kind::SyncChoice(_))
    }
    /// The section on the device: System, Display, Reader, Controls or none.
    pub fn category(&self) -> u8 {
        match self.group {
            STR_CAT_SYSTEM => 0,
            STR_CAT_DISPLAY => 1,
            STR_CAT_READER => 2,
            STR_CAT_CONTROLS => 3,
            _ => 4,
        }
    }

    pub fn descriptor(&self) -> Descriptor {
        Descriptor {
            category: self.category(),
            field: self.area,
            text: self.text,
            control: self.control,
            theme: matches!(self.kind, Kind::Theme(_)),
        }
    }

    /// The number of labels in the table itself. The choices from files are in
    /// [super::files].
    pub fn count(&self, board: Board) -> u8 {
        match self.kind {
            Kind::Choice(labels) | Kind::SyncChoice(labels) => labels.len() as u8,
            Kind::Theme(labels) => labels.len() as u8 - u8::from(!board.has(COVER_GRID)),
            Kind::Coded(coded) => coded.present(board).count() as u8,
            Kind::Family => 1,
            _ => 0,
        }
    }
    pub fn label(&self, board: Board, choice: usize) -> Option<Message> {
        if choice >= self.count(board).into() {
            return None;
        }
        match self.kind {
            Kind::Choice(labels) | Kind::SyncChoice(labels) | Kind::Theme(labels) => {
                labels.get(choice).copied()
            }
            Kind::Coded(coded) => coded.present(board).nth(choice).map(|(_, label)| label),
            Kind::Family => Some(STR_NOTO_SANS),
            _ => None,
        }
    }
    /// A choice between Off and On is a switch.
    pub fn off_on(&self) -> bool {
        matches!(self.kind, Kind::Choice(&[STR_STATE_OFF, STR_STATE_ON]))
            || matches!(self.kind, Kind::SyncChoice(&[STR_STATE_OFF, STR_STATE_ON]))
    }
    /// The screens show a switch without a label.
    pub fn is_switch(&self) -> bool {
        matches!(self.kind, Kind::Toggle) || self.off_on()
    }
    /// The number that stands for a stored byte on the screens and the web page.
    pub fn display(&self, board: Board, stored: u8) -> u8 {
        match self.kind {
            Kind::Coded(coded) => coded
                .present(board)
                .position(|(value, _)| value == stored)
                .map_or(coded.missing, |i| i as u8),
            _ => stored,
        }
    }
    /// The byte to store for a choice. Callers check the choice first.
    pub fn store(&self, board: Board, choice: u8) -> u8 {
        match self.kind {
            Kind::Coded(coded) => coded
                .present(board)
                .nth(choice.into())
                .map_or(coded.missing, |(value, _)| value),
            _ => choice,
        }
    }
    pub fn value(&self, board: Board, record: &impl Read) -> u8 {
        self.display(board, record.get(self.at))
    }
}
impl Coded {
    fn present(&self, board: Board) -> impl Iterator<Item = (u8, Message)> + '_ {
        self.choices
            .iter()
            .enumerate()
            .filter(move |(_, &(_, fact))| board.has(fact))
            .map(|(value, &(label, _))| (value as u8, label))
    }
}

const POWER: &[(Message, Fact)] = &[
    (STR_IGNORE, ALWAYS),
    (STR_SLEEP, ALWAYS),
    (STR_PAGE_TURN, ALWAYS),
    (STR_FORCE_REFRESH, ALWAYS),
    (STR_FOOTNOTES, ALWAYS),
    (STR_CONFIRM, TOUCH),
    (STR_SAVE_CLIPPING, NO_TOUCH),
    (STR_BOOKMARK_OPTION, READER_KEYS),
    (STR_KOSYNC, READER_KEYS),
    (STR_READER_MENU, READER_KEYS),
    (STR_FRONTLIGHT, LIGHT),
];
static DOUBLE_POWER: Coded = Coded {
    choices: POWER,
    missing: 0,
};
// A single click has no choice for the light, but the stored number is valid.
static SHORT_POWER: Coded = Coded {
    choices: POWER.split_at(POWER.len() - 1).0,
    missing: 0,
};
static LONG_PRESS_MENU: Coded = Coded {
    choices: &[
        (STR_KOSYNC, ALWAYS),
        (STR_DISABLED, ALWAYS),
        (STR_BOOKMARK_OPTION, ALWAYS),
        (STR_DICTIONARY, ALWAYS),
        (STR_READER_MENU, HOME_KEY),
        (STR_SAVE_CLIPPING, ALWAYS),
        (STR_FOOTNOTES, ALWAYS),
    ],
    missing: 1,
};
/// One more than the largest stored number of each action.
pub const POWER_ACTIONS: u8 = POWER.len() as u8;
pub const LONG_PRESS_ACTIONS: u8 = LONG_PRESS_MENU.choices.len() as u8;

const OFF_ON: Kind = Kind::Choice(&[STR_STATE_OFF, STR_STATE_ON]);
const GESTURE: Kind = Kind::Choice(&[
    STR_TAP_AND_SWIPE,
    STR_TAP_ONLY,
    STR_SWIPE_ONLY,
    STR_INVERTED_TAP,
    STR_DISABLED,
]);
const BAR: Kind = Kind::Choice(&[STR_BOOK, STR_CHAPTER, STR_HIDE]);
const HOME_ACTION: Kind = Kind::Choice(&ACTIONS);
const SYNC_OFF_ON: Kind = Kind::SyncChoice(&[STR_STATE_OFF, STR_STATE_ON]);
use Kind::{Choice, Range, SyncChoice, SyncText, Toggle};

const DISPLAY: Message = STR_CAT_DISPLAY;
const READER: Message = STR_CAT_READER;
const CONTROLS: Message = STR_CAT_CONTROLS;
const SYSTEM: Message = STR_CAT_SYSTEM;
const SYNC: Message = STR_KOREADER_SYNC;
const LIGHT_GROUP: Message = STR_FRONTLIGHT;
const STATUS: Message = STR_CUSTOMISE_STATUS_BAR;
/// No section and no web group.
pub const NO_GROUP: Message = STR_NONE_OPT;

#[rustfmt::skip]
pub static TABLE: &[Row] = &[
    // Display.
    row(key!("sleepScreen"), STR_SLEEP_SCREEN, DISPLAY, sleepScreen, Choice(&[
        STR_DARK, STR_LIGHT, STR_CUSTOM, STR_COVER, STR_COVER_CUSTOM, STR_NONE_OPT, STR_QUICK_RESUME,
        STR_TRANSPARENT, STR_COVER_TRANSPARENT,
    ])),
    row(key!("sleepScreenCoverMode"), STR_SLEEP_COVER_MODE, DISPLAY, sleepScreenCoverMode, Choice(&[STR_FIT, STR_CROP])),
    row(key!("sleepScreenCoverFilter"), STR_SLEEP_COVER_FILTER, DISPLAY, sleepScreenCoverFilter,
        Choice(&[STR_NONE_OPT, STR_FILTER_CONTRAST, STR_INVERTED])),
    row(key!("quickResumeSleepScreen"), STR_QUICK_RESUME_TIMEOUT, DISPLAY, quickResumeSleepScreen, OFF_ON),
    row(key!("hideBatteryPercentage"), STR_HIDE_BATTERY, DISPLAY, hideBatteryPercentage,
        Choice(&[STR_NEVER, STR_IN_READER, STR_ALWAYS])),
    row(key!("refreshFrequency"), STR_REFRESH_FREQ, DISPLAY, refreshFrequency,
        Choice(&[STR_PAGES_1, STR_PAGES_5, STR_PAGES_10, STR_PAGES_15, STR_PAGES_30, STR_NEVER])),
    row(key!("uiTheme"), STR_UI_THEME, DISPLAY, uiTheme, Kind::Theme(&[
        STR_THEME_CLASSIC, STR_THEME_LYRA, STR_THEME_LYRA_EXTENDED, STR_THEME_ROUNDEDRAFF, STR_THEME_COVER_GRID,
    ])),
    // Saved on every button board, but offered only where the renderer uses it.
    row(key!("fadingFix"), STR_SUNLIGHT_FADING_FIX, DISPLAY, fadingFix, Toggle).when(NO_TOUCH).web(FADING_FIX).area(3),
    row(key!("frontlightRestoreOnWake"), STR_RESTORE_LIGHT_ON_WAKE, DISPLAY, frontlightRestoreOnWake, Toggle)
        .when(LIGHT_BUILD).show(LIGHT_FREE),
    row(key!("screenInverted"), STR_NIGHT_MODE, DISPLAY, screenInverted, Toggle).show(NIGHT_FREE),
    // Reader.
    row(key!("fontFamily"), STR_FONT_FAMILY, READER, fontFamily, Kind::Family).text(),
    row(key!("fontSize"), STR_FONT_SIZE, READER, fontPointSize, Kind::Size).text(),
    row(key!("lineHeight"), STR_LINE_SPACING, READER, lineSpacing, Choice(&[
        STR_SPACING_0_PERCENT, STR_SPACING_PLUS_10_PERCENT, STR_SPACING_PLUS_20_PERCENT_DEFAULT,
        STR_SPACING_PLUS_30_PERCENT, STR_SPACING_PLUS_45_PERCENT, STR_SPACING_PLUS_60_PERCENT,
        STR_SPACING_PLUS_75_PERCENT,
    ])).text(),
    row(key!("wordSpacing"), STR_WORD_SPACING, READER, wordSpacing, Range(50, 200, 25)).text(),
    row(key!("characterSpacing"), STR_CHARACTER_SPACING, READER, characterSpacing, Choice(&[
        STR_SPACING_MINUS_2, STR_SPACING_MINUS_1, STR_SPACING_ZERO, STR_SPACING_PLUS_1, STR_SPACING_PLUS_2,
    ])).text(),
    row(key!("screenMargin"), STR_SCREEN_MARGIN, READER, screenMargin, Range(5, 40, 5)).text(),
    row(key!("paragraphAlignment"), STR_PARA_ALIGNMENT, READER, paragraphAlignment,
        Choice(&[STR_JUSTIFY, STR_ALIGN_LEFT, STR_CENTER, STR_ALIGN_RIGHT, STR_BOOK_S_STYLE])).text(),
    row(key!("embeddedStyle"), STR_EMBEDDED_STYLE, READER, embeddedStyle, Toggle).text(),
    row(key!("publisherFonts"), STR_PUBLISHER_FONTS, READER, publisherFonts,
        Choice(&[STR_STATE_OFF, STR_PUBLISHER_FONTS_ACCENTS, STR_PUBLISHER_FONTS_ALL])).when(VECTOR_BUILD).text(),
    row(key!("focusReadingEnabled"), STR_FOCUS_READING, READER, focusReadingEnabled, Toggle).text(),
    row(key!("hyphenationEnabled"), STR_HYPHENATION, READER, hyphenationEnabled, Toggle).text(),
    row(key!("orientation"), STR_ORIENTATION, READER, orientation,
        Choice(&[STR_PORTRAIT, STR_LANDSCAPE_CW, STR_ORIENTATION_INVERTED, STR_LANDSCAPE_CCW])),
    row(key!("extraParagraphSpacing"), STR_EXTRA_SPACING, READER, extraParagraphSpacing, Toggle).text(),
    row(key!("paragraphIndentSpaces"), STR_PARAGRAPH_INDENTATION, READER, paragraphIndentSpaces, Range(0, 5, 1)).text(),
    row(key!("textAntiAliasing"), STR_TEXT_AA, READER, textAntiAliasing, Toggle).text(),
    row(key!("imageRendering"), STR_IMAGES, READER, imageRendering,
        Choice(&[STR_IMAGES_DISPLAY, STR_IMAGES_PLACEHOLDER, STR_IMAGES_SUPPRESS, STR_IMAGES_DISPLAY_BW])),
    row(key!("readerMenuStyle"), STR_READER_MENU_STYLE, READER, readerMenuStyle,
        Choice(&[STR_MENU_STYLE_LIST, STR_MENU_STYLE_TOOLBAR])),
    // Both rows need a dictionary on the card. The name is saved without a row.
    row(key!("dictionaryName"), STR_DICTIONARY, READER, dictionaryName, Kind::Dictionary).show(DICTIONARIES),
    row(key!("vocabularyHistoryEnabled"), STR_SAVE_VOCABULARY_LOOKUPS, READER, vocabularyHistoryEnabled, Toggle)
        .show(DICTIONARIES),
    // Controls.
    row(key!("vibration"), STR_VIBRATION, CONTROLS, vibration,
        Choice(&[STR_VIBRATION_TOUCH, STR_VIBRATION_TOUCH_PAGE, STR_STATE_OFF])).when(HAPTIC_BUILD),
    row(key!("hapticIntensity"), STR_HAPTIC_INTENSITY, CONTROLS, hapticIntensity,
        Choice(&[STR_HAPTIC_LOW, STR_HAPTIC_MEDIUM, STR_HAPTIC_HIGH])).when(HAPTIC_BUILD),
    row(key!("sideButtonLayout"), STR_SIDE_BTN_LAYOUT, CONTROLS, sideButtonLayout,
        Choice(&[STR_PREV_NEXT, STR_NEXT_PREV, STR_DISABLED, STR_NEXT_NEXT, STR_PREV_PREV])).control(Control::Side),
    row(key!("slideSwitchAction"), STR_SLIDE_SWITCH, CONTROLS, slideSwitchAction,
        Choice(&[STR_FRONTLIGHT, STR_NIGHT_MODE, STR_TOUCH_READER_CONTROLS])).when(SLIDE_BUILD),
    row(key!("touchReaderControls"), STR_TOUCH_READER_CONTROLS, CONTROLS, touchReaderControls, Toggle)
        .when(TOUCH).show(TOUCH_FREE).control(Control::Touch),
    row(key!("pageTurnGesture"), STR_NEXT_PAGE_GESTURE, CONTROLS, pageTurnGesture, GESTURE)
        .when(TOUCH).control(Control::Touch),
    row(key!("previousPageGesture"), STR_PREV_PAGE_GESTURE, CONTROLS, previousPageGesture, GESTURE)
        .when(TOUCH).control(Control::Touch),
    // Only the capacitive Home key leaves the bottom edge free for a swipe.
    // The old key stays: old files have 0 for Off and 1 for Tap.
    row(key!("tapForReaderMenu"), STR_SHOW_READER_MENU, CONTROLS, showReaderMenu,
        Choice(&[STR_STATE_OFF, STR_STATE_TAP, STR_STATE_SWIPE_UP])).when(HOME_KEY).control(Control::Touch),
    row(key!("frontButtonFollowOrientation"), STR_FRONT_BTN_FOLLOW_ORIENTATION, CONTROLS, frontButtonFollowOrientation,
        Toggle).when(NO_TOUCH).control(Control::Front),
    row(key!("sideButtonFollowOrientation"), STR_SIDE_BTN_FOLLOW_ORIENTATION, CONTROLS, sideButtonFollowOrientation, Toggle)
        .control(Control::Side),
    row(key!("longPressButtonBehavior"), STR_LONG_PRESS_BEHAVIOR, CONTROLS, longPressButtonBehavior, Choice(&[
        STR_LONG_PRESS_BEHAVIOR_OFF, STR_LONG_PRESS_BEHAVIOR_SKIP, STR_LONG_PRESS_BEHAVIOR_ORIENTATION,
    ])).control(Control::LongPress),
    // The Home button or the power button has these shortcuts on touch boards.
    row(key!("longPressMenuFunction"), STR_LONG_PRESS_MENU, CONTROLS, longPressMenuFunction, Kind::Coded(&LONG_PRESS_MENU))
        .show(NO_TOUCH).control(Control::LongPressMenu),
    row(key!("doublePwrBtn"), STR_POWER_DOUBLE_CLICK, CONTROLS, doublePwrBtn, Kind::Coded(&DOUBLE_POWER))
        .when(DOUBLE_CLICK).control(Control::Power),
    row(key!("shortPwrBtn"), STR_SHORT_PWR_BTN, CONTROLS, shortPwrBtn, Kind::Coded(&SHORT_POWER)).control(Control::Power),
    // Always saved: a failed probe on one start must not drop the value.
    row(key!("tiltPageTurn"), STR_TILT_PAGE_TURN, CONTROLS, tiltPageTurn,
        Choice(&[STR_STATE_OFF, STR_NORMAL, STR_INVERTED])).show(TILT),
    row(key!("backShortToFileBrowser"), STR_BACK_SHORT_TO_FILE_BROWSER, CONTROLS, backShortToFileBrowser, Toggle)
        .when(NO_TOUCH).control(Control::Front),
    // The Plugins row of the General section changes these.
    row(key!("pluginsEnabled"), STR_PLUGINS, NO_GROUP, pluginsEnabled, Toggle).web(NEVER),
    row(key!("pluginHubPromptHidden"), STR_PLUGIN_HUB, NO_GROUP, pluginHubPromptHidden, Toggle).web(NEVER),
    // System. Thirty-one minutes stands for never.
    row(key!("sleepTimeoutMinutes"), STR_TIME_TO_SLEEP, SYSTEM, sleepTimeoutMinutes, Range(1, 31, 1)).area(2),
    row(key!("showHiddenFiles"), STR_SHOW_HIDDEN_FILES, SYSTEM, showHiddenFiles, Toggle),
    row(key!("showFileExtensions"), STR_SHOW_FILE_EXTENSIONS, SYSTEM, showFileExtensions, Toggle),
    row(key!("libraryUseMetadata"), STR_LIBRARY_USE_METADATA, SYSTEM, libraryUseMetadata, Toggle).area(1),
    row(key!("libraryRecentOpenedOnly"), STR_LIBRARY_RECENT_OPENED_ONLY, SYSTEM, libraryRecentOpenedOnly, Toggle).area(1),
    row(key!("removeReadBooksFromRecents"), STR_REMOVE_READ_FROM_RECENTS, SYSTEM, removeReadBooksFromRecents, Toggle)
        .area(1),
    row(key!("moveFinishedToReadFolder"), STR_MOVE_FINISHED_TO_READ, SYSTEM, moveFinishedToReadFolder, Toggle).area(1),
    // The catalog screens change these two, so they have no section.
    row(key!("opdsDownloadFolder"), STR_OPDS_DOWNLOAD_FOLDER, NO_GROUP, opdsDownloadFolder, Kind::Text(64)),
    row(key!("opdsFilenameFormat"), STR_OPDS_FILENAME_FORMAT, NO_GROUP, opdsFilenameFormat,
        Choice(&[STR_FMT_AUTHOR_TITLE, STR_FMT_TITLE_AUTHOR, STR_FMT_TITLE, STR_FMT_SERVER_FILENAME])),
    // The light panel owns these on the device. Their group exists only on the web page.
    row(key!("frontlightBrightness"), STR_BRIGHTNESS, LIGHT_GROUP, frontlightBrightness, Range(0, 100, 5)).show(LIGHT),
    row(key!("frontlightWarmth"), STR_WARMTH, LIGHT_GROUP, frontlightWarmth, Range(0, 100, 5))
        .when(WARM_BUILD).show(WARM_LIGHT_ON),
    row(key!("frontlightOn"), STR_FRONTLIGHT, LIGHT_GROUP, frontlightOn, Toggle).show(LIGHT),
    // Reading progress sync, from its own store.
    row(key!("koUsername"), STR_KOREADER_USERNAME, SYNC, NOWHERE, SyncText(false)),
    row(key!("koPassword"), STR_KOREADER_PASSWORD, SYNC, NOWHERE, SyncText(true)),
    row(key!("koServerUrl"), STR_SYNC_SERVER_URL, SYNC, NOWHERE, SyncText(false)),
    row(key!("koHeader1Name"), STR_KOREADER_CUSTOM_HEADER_1_NAME, SYNC, NOWHERE, SyncText(false)),
    row(key!("koHeader1Value"), STR_KOREADER_CUSTOM_HEADER_1_VALUE, SYNC, NOWHERE, SyncText(true)),
    row(key!("koHeader2Name"), STR_KOREADER_CUSTOM_HEADER_2_NAME, SYNC, NOWHERE, SyncText(false)),
    row(key!("koHeader2Value"), STR_KOREADER_CUSTOM_HEADER_2_VALUE, SYNC, NOWHERE, SyncText(true)),
    row(key!("koServerType"), STR_SERVER_TYPE, SYNC, NOWHERE, SyncChoice(&[STR_CROSSPOINT, STR_KOSYNC_SERVER, STR_OTHER])),
    row(key!("koMatchMethod"), STR_DOCUMENT_MATCHING, SYNC, NOWHERE, SyncChoice(&[STR_FILENAME, STR_BINARY])),
    row(key!("koSendMetadata"), STR_SEND_METADATA, SYNC, NOWHERE, SYNC_OFF_ON),
    row(key!("koSyncBehavior"), STR_SYNC_BEHAVIOR, SYNC, NOWHERE, SyncChoice(&[STR_ASK_EVERY_TIME, STR_SMART_SYNC])),
    row(key!("koSyncClippings"), STR_SYNC_CLIPPINGS, SYNC, NOWHERE, SYNC_OFF_ON),
    row(key!("koSyncOnSleep"), STR_SYNC_ON_SLEEP, SYNC, NOWHERE, SYNC_OFF_ON),
    // Status bar and clock. The device has screens of their own for them.
    row(key!("statusBarChapterPageCount"), STR_CHAPTER_PAGE_COUNT, STATUS, statusBarChapterPageCount, Toggle),
    row(key!("statusBarBookProgressPercentage"), STR_BOOK_PROGRESS_PERCENTAGE, STATUS, statusBarBookProgressPercentage,
        Toggle),
    row(key!("statusBarProgressBar"), STR_PROGRESS_BAR, STATUS, statusBarProgressBar, BAR),
    row(key!("statusBarProgressBarThickness"), STR_PROGRESS_BAR_THICKNESS, STATUS, statusBarProgressBarThickness,
        Choice(&[STR_PROGRESS_BAR_THIN, STR_PROGRESS_BAR_MEDIUM, STR_PROGRESS_BAR_THICK])),
    row(key!("statusBarTitle"), STR_TITLE, STATUS, statusBarTitle, BAR),
    row(key!("statusBarBattery"), STR_BATTERY, STATUS, statusBarBattery, Toggle),
    row(key!("xtcStatusBarMode"), STR_XTC_STATUS_BAR, STATUS, xtcStatusBarMode, Choice(&[STR_HIDE, STR_BOTTOM, STR_TOP])),
    row(key!("statusBarClock"), STR_CLOCK, STATUS, statusBarClock, Choice(&[STR_HIDE, STR_DIR_RIGHT, STR_DIR_LEFT]))
        .show(CLOCK),
    // The old offset in quarter hours plus 48. clock/zones.rs turns it into a time zone.
    row(key!("clockUtcOffsetQ"), STR_CLOCK, STATUS, clockUtcOffsetQ, Range(0, 104, 1)).show(CLOCK).web(NEVER),
    row(key!("clockFormat"), STR_CLOCK_FORMAT, STATUS, clockFormat, Choice(&[STR_CLOCK_FORMAT_24H, STR_CLOCK_FORMAT_12H]))
        .show(CLOCK),
    // An index into the table of time zones. 255 means not chosen yet.
    row(key!("clockTimezone"), STR_TIMEZONE, STATUS, clockTimezone, Range(0, 255, 1)).show(CLOCK).web(NEVER),
    row(key!("clockDst"), STR_CLOCK_DST, STATUS, clockDst, Choice(&[STR_CLOCK_DST_AUTO, STR_STATE_ON, STR_STATE_OFF]))
        .show(CLOCK),
    row(key!("clockShowHeader"), STR_CLOCK_IN_HEADER, STATUS, clockShowInHeader, Toggle).show(CLOCK),
    // Off makes the device set the clock again at the next Wi-Fi connection.
    row(key!("clockHasBeenSynced"), STR_CLOCK_SYNCED, STATUS, clockHasBeenSynced, Toggle).show(CLOCK),
    row(key!("homeButtonTapAction"), STR_HOME_BUTTON_TAP, CONTROLS, homeButtonTapAction, HOME_ACTION)
        .when(HOME_KEY).area(5),
    row(key!("homeButtonDoubleTapAction"), STR_HOME_BUTTON_DOUBLE_TAP, CONTROLS, homeButtonDoubleTapAction, HOME_ACTION)
        .when(HOME_KEY).area(5),
    row(key!("homeButtonLongPressAction"), STR_HOME_BUTTON_LONG_PRESS, CONTROLS, homeButtonLongPressAction, HOME_ACTION)
        .when(HOME_KEY).area(5),
];
