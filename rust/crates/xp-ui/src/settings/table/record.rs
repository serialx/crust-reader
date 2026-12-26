#![allow(unsafe_code)]
//! Where each settings field is in the native settings object. The compiler
//! checks this list against the C header, and C++ checks the header against
//! the class (src/CrossPointSettings.cpp).
use core::ptr;

pub type At = u16;
/// A row without a field in the settings object.
pub const NOWHERE: At = At::MAX;

macro_rules! fields {
    ($($name:ident $at:literal $size:literal)*) => {
        /// Offsets from the first field, under the native names.
        #[allow(non_upper_case_globals)]
        pub mod at {
            $(pub const $name: super::At = $at;)*
        }
        const FIELDS: &[(&str, u32, u32)] = &[$((stringify!($name), $at, $size)),*];
    };
}
fields! {
    vibration 0 1
    hapticIntensity 1 1
    sleepScreen 2 1
    screenInverted 3 1
    sleepScreenCoverMode 4 1
    sleepScreenCoverFilter 5 1
    statusBarChapterPageCount 6 1
    statusBarBookProgressPercentage 7 1
    statusBarProgressBar 8 1
    statusBarProgressBarThickness 9 1
    statusBarTitle 10 1
    statusBarBattery 11 1
    xtcStatusBarMode 12 1
    statusBarClock 13 1
    clockUtcOffsetQ 14 1
    clockFormat 15 1
    clockTimezone 16 1
    clockDst 17 1
    clockShowInHeader 18 1
    clockHasBeenSynced 19 1
    extraParagraphSpacing 20 1
    paragraphIndentSpaces 21 1
    wordSpacing 22 1
    characterSpacing 23 1
    textAntiAliasing 24 1
    shortPwrBtn 25 1
    doublePwrBtn 26 1
    homeButtonTapAction 27 1
    homeButtonDoubleTapAction 28 1
    homeButtonLongPressAction 29 1
    orientation 30 1
    frontButtonLayout 31 1
    sideButtonLayout 32 1
    frontButtonFollowOrientation 33 1
    sideButtonFollowOrientation 34 1
    frontButtonBack 35 1
    frontButtonConfirm 36 1
    frontButtonLeft 37 1
    frontButtonRight 38 1
    fontFamily 39 1
    fontPointSize 40 1
    lineSpacing 41 1
    paragraphAlignment 42 1
    sleepTimeoutMinutes 43 1
    refreshFrequency 44 1
    hyphenationEnabled 45 1
    screenMargin 46 1
    opdsDownloadFolder 47 64
    opdsFilenameFormat 111 1
    hideBatteryPercentage 112 1
    longPressButtonBehavior 113 1
    longPressMenuFunction 114 1
    uiTheme 115 1
    fadingFix 116 1
    embeddedStyle 117 1
    focusReadingEnabled 118 1
    readerMenuStyle 119 1
    sdFontFamilyName 120 32
    publisherFonts 152 1
    dictionaryName 153 128
    uiFontFamilyName 281 128
    vocabularyHistoryEnabled 409 1
    pluginsEnabled 410 1
    pluginHubPromptHidden 411 1
    showHiddenFiles 412 1
    libraryUseMetadata 413 1
    libraryRecentOpenedOnly 414 1
    showFileExtensions 415 1
    removeReadBooksFromRecents 416 1
    moveFinishedToReadFolder 417 1
    backShortToFileBrowser 418 1
    imageRendering 419 1
    tiltPageTurn 420 1
    touchReaderControls 421 1
    pageTurnGesture 422 1
    previousPageGesture 423 1
    showReaderMenu 424 1
    frontlightBrightness 425 1
    frontlightWarmth 426 1
    frontlightOn 427 1
    frontlightRestoreOnWake 428 1
    slideSwitchAction 429 1
    language 430 1
    keyboardLayouts 431 2
    ble 435 268
    quickResumeSleepScreen 703 1
}

const HEADER: &[u8] = include_bytes!("../../../../xp-ffi/include/xp_settings_table.h");

const fn literal(text: &[u8], mut at: usize, expected: &[u8]) -> usize {
    let mut i = 0;
    while i < expected.len() {
        assert!(
            text[at] == expected[i],
            "settings field differs from the C header"
        );
        at += 1;
        i += 1;
    }
    at
}
const fn number(text: &[u8], mut at: usize, expected: u32) -> usize {
    let mut value = 0;
    while text[at].is_ascii_digit() {
        value = value * 10 + (text[at] - b'0') as u32;
        at += 1;
    }
    assert!(
        value == expected,
        "settings field differs from the C header"
    );
    at
}
const fn blank(text: &[u8], mut at: usize) -> usize {
    while matches!(text[at], b' ' | b'\\' | b'\n') {
        at += 1;
    }
    at
}
// The entries of the header list must be those of FIELDS, in this order.
const _: () = {
    let start = b"#define XP_SETTINGS_FIELDS(X)";
    let mut at = 0;
    let mut same = 0;
    while same < start.len() {
        same = if HEADER[at] == start[same] {
            same + 1
        } else {
            (HEADER[at] == start[0]) as usize
        };
        at += 1;
    }
    let mut i = 0;
    while i < FIELDS.len() {
        let (name, offset, size) = FIELDS[i];
        at = literal(HEADER, blank(HEADER, at), b"X(");
        at = literal(HEADER, at, name.as_bytes());
        at = literal(HEADER, at, b", ");
        at = number(HEADER, at, offset);
        at = literal(HEADER, at, b", ");
        at = number(HEADER, at, size);
        at = literal(HEADER, at, b")");
        i += 1;
    }
    assert!(
        HEADER[blank(HEADER, at)] != b'X',
        "the C header has more fields"
    );
};

/// The live settings object. The loop task owns every change. Bytes are read
/// and written one at a time, as the native code does.
#[derive(Clone, Copy)]
pub struct Record(*mut u8);
impl Record {
    /// # Safety
    /// `first` is the first field of a settings object with the layout above,
    /// and stays valid while this value is used.
    pub const unsafe fn new(first: *mut u8) -> Self {
        Self(first)
    }
    /// The address of a field, for the owners that keep one.
    pub fn field(self, at: At) -> *mut u8 {
        debug_assert!(at != NOWHERE);
        self.0.wrapping_add(at.into())
    }
    pub fn get(self, at: At) -> u8 {
        unsafe { self.field(at).read() }
    }
    pub fn set(self, at: At, value: u8) {
        unsafe { self.field(at).write(value) }
    }
    /// The text before the first NUL.
    pub fn text<'a>(self, at: At, capacity: u8) -> &'a [u8] {
        let text = unsafe { core::slice::from_raw_parts(self.field(at), capacity.into()) };
        &text[..text.iter().position(|&b| b == 0).unwrap_or(text.len())]
    }
    /// Store what fits, stop at a NUL and clear the rest.
    pub fn put_text(self, at: At, capacity: u8, text: &[u8]) {
        let room = usize::from(capacity).saturating_sub(1);
        let mut len = 0;
        while len < text.len().min(room) && text[len] != 0 {
            len += 1;
        }
        unsafe {
            ptr::copy(text.as_ptr(), self.field(at), len);
            ptr::write_bytes(self.field(at).add(len), 0, usize::from(capacity) - len);
        }
    }
}
