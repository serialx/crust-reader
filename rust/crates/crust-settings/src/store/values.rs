#![forbid(unsafe_code)]
//! Field layout and exclusive document image. The keyboard mask is two bytes. BLE occupies one bounded
//! region and its remote tables are managed by the radio owner.
pub const BYTES: usize = 704;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Field {
    offset: u16,
    bytes: u16,
}
impl Field {
    pub const fn start(self) -> usize {
        self.offset as usize
    }
    pub const fn len(self) -> usize {
        self.bytes as usize
    }
    pub const fn is_empty(self) -> bool {
        self.bytes == 0
    }
    pub(super) fn range(self) -> core::ops::Range<usize> {
        self.start()..self.start() + self.len()
    }
}
/// A row such as a sync credential that has its own store.
pub const NOWHERE: Field = Field {
    offset: 0,
    bytes: 0,
};

macro_rules! fields {
    ($($name:ident $at:literal $size:literal $default:literal)*) => {
        #[allow(non_upper_case_globals)]
        pub mod at {
            use super::Field;
            $(pub const $name: Field = Field {offset: $at, bytes: $size};)*
        }
        pub const FIELDS: &[(&str, Field)] = &[$((stringify!($name), at::$name)),*];
        const DEFAULTS: [u8; BYTES] = {
            let mut raw = [0; BYTES];
            $(raw[$at] = $default;)*
            raw[at::ble.start()+1] = 1; // pick the first remote
            raw
        };
    }
}

// Field, byte, capacity and initial value of the first byte.
fields! {
    vibration 0 1 2
    hapticIntensity 1 1 2
    sleepScreen 2 1 0
    screenInverted 3 1 0
    sleepScreenCoverMode 4 1 0
    sleepScreenCoverFilter 5 1 0
    statusBarChapterPageCount 6 1 1
    statusBarBookProgressPercentage 7 1 1
    statusBarProgressBar 8 1 2
    statusBarProgressBarThickness 9 1 1
    statusBarTitle 10 1 1
    statusBarBattery 11 1 1
    xtcStatusBarMode 12 1 0
    statusBarClock 13 1 0
    clockUtcOffsetQ 14 1 48
    clockFormat 15 1 0
    clockTimezone 16 1 255
    clockDst 17 1 0
    clockShowInHeader 18 1 0
    clockHasBeenSynced 19 1 0
    extraParagraphSpacing 20 1 1
    paragraphIndentSpaces 21 1 2
    wordSpacing 22 1 100
    characterSpacing 23 1 2
    textAntiAliasing 24 1 1
    shortPwrBtn 25 1 0
    doublePwrBtn 26 1 0
    homeButtonTapAction 27 1 0
    homeButtonDoubleTapAction 28 1 10
    homeButtonLongPressAction 29 1 9
    orientation 30 1 0
    frontButtonLayout 31 1 0
    sideButtonLayout 32 1 0
    frontButtonFollowOrientation 33 1 0
    sideButtonFollowOrientation 34 1 0
    frontButtonBack 35 1 0
    frontButtonConfirm 36 1 1
    frontButtonLeft 37 1 2
    frontButtonRight 38 1 3
    fontFamily 39 1 0
    fontPointSize 40 1 14
    lineSpacing 41 1 2
    paragraphAlignment 42 1 0
    sleepTimeoutMinutes 43 1 10
    refreshFrequency 44 1 3
    hyphenationEnabled 45 1 0
    screenMargin 46 1 5
    opdsDownloadFolder 47 64 0
    opdsFilenameFormat 111 1 0
    hideBatteryPercentage 112 1 0
    longPressButtonBehavior 113 1 0
    longPressMenuFunction 114 1 1
    uiTheme 115 1 1
    fadingFix 116 1 0
    embeddedStyle 117 1 1
    focusReadingEnabled 118 1 0
    readerMenuStyle 119 1 0
    sdFontFamilyName 120 32 0
    publisherFonts 152 1 1
    dictionaryName 153 128 0
    uiFontFamilyName 281 128 0
    vocabularyHistoryEnabled 409 1 0
    pluginsEnabled 410 1 0
    pluginHubPromptHidden 411 1 0
    showHiddenFiles 412 1 0
    libraryUseMetadata 413 1 1
    libraryRecentOpenedOnly 414 1 0
    showFileExtensions 415 1 1
    removeReadBooksFromRecents 416 1 0
    moveFinishedToReadFolder 417 1 0
    backShortToFileBrowser 418 1 0
    imageRendering 419 1 0
    tiltPageTurn 420 1 0
    touchReaderControls 421 1 1
    pageTurnGesture 422 1 2
    previousPageGesture 423 1 2
    showReaderMenu 424 1 1
    frontlightBrightness 425 1 60
    frontlightWarmth 426 1 50
    frontlightOn 427 1 0
    frontlightRestoreOnWake 428 1 1
    slideSwitchAction 429 1 0
    language 430 1 0
    keyboardLayouts 431 2 0
    ble 435 268 0
    quickResumeSleepScreen 703 1 0
}

const _: () = {
    let mut end = 0;
    let mut i = 0;
    while i < FIELDS.len() {
        let (_, field) = FIELDS[i];
        assert!(field.start() >= end && !field.is_empty());
        end = field.start() + field.len();
        i += 1;
    }
    assert!(end == BYTES);
};

/// The web editor still borrows names. The document codec instead sends
/// field identities to the output, so no live name has to be borrowed.
pub trait Get {
    fn get(&self, field: Field) -> u8;
}
pub trait Read: Get {
    fn text(&self, field: Field) -> &[u8];
}
pub trait Write: Get {
    fn set(&mut self, field: Field, value: u8);
    fn put_text(&mut self, field: Field, value: &[u8]);
}
pub trait Document: Write {
    fn is_empty(&self, field: Field) -> bool;
    fn layouts(&self) -> u16;
    fn set_layouts(&mut self, value: u16);
}

/// An unpublished image for validation of defaults and migrations.
#[repr(transparent)]
pub struct Image([u8; BYTES]);
impl Image {
    pub fn initialize(&mut self, double_is_light: bool) {
        self.0.copy_from_slice(&DEFAULTS);
        if double_is_light {
            self.set(at::doublePwrBtn, super::schema::POWER_ACTIONS - 1);
        }
    }
    pub const fn empty() -> Self {
        Self([0; BYTES])
    }
    pub fn bytes(&self) -> &[u8; BYTES] {
        &self.0
    }
    pub fn field(&self, field: Field) -> &[u8] {
        &self.0[field.range()]
    }
    pub fn field_mut(&mut self, field: Field) -> &mut [u8] {
        &mut self.0[field.range()]
    }
}

impl Get for Image {
    fn get(&self, field: Field) -> u8 {
        self.field(field)[0]
    }
}
impl Read for Image {
    fn text(&self, field: Field) -> &[u8] {
        text(self.field(field))
    }
}
impl Write for Image {
    fn set(&mut self, field: Field, value: u8) {
        self.field_mut(field)[0] = value;
    }
    fn put_text(&mut self, field: Field, value: &[u8]) {
        put_text(self.field_mut(field), value);
    }
}
impl Document for Image {
    fn is_empty(&self, field: Field) -> bool {
        self.get(field) == 0
    }
    fn layouts(&self) -> u16 {
        let mask = self.field(at::keyboardLayouts);
        u16::from_le_bytes([mask[0], mask[1]])
    }
    fn set_layouts(&mut self, value: u16) {
        self.field_mut(at::keyboardLayouts)
            .copy_from_slice(&value.to_le_bytes());
    }
}
pub fn text(bytes: &[u8]) -> &[u8] {
    &bytes[..bytes.iter().position(|&v| v == 0).unwrap_or(bytes.len())]
}
pub fn put_text(slot: &mut [u8], value: &[u8]) {
    let n = text(&value[..value.len().min(slot.len().saturating_sub(1))]).len();
    slot[..n].copy_from_slice(&value[..n]);
    slot[n..].fill(0);
}
