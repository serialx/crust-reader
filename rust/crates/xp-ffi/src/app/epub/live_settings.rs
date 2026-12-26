// SAFETY(unsafe_code): Only builds without the SD catalog need the native font resolver.
use super::{
    abi::{XpEpubLeaves, XpEpubRenderSpec, XpEpubSettings},
    app_abi::Text,
};
use crate::settings::table::record;
use xp_ui::settings::table::record::{at, At};

const BLE_ENABLED: At = at::ble + core::mem::offset_of!(crate::ble::Config, enabled) as At;

#[cfg(not(feature = "sd-font-catalog"))]
unsafe extern "C" {
    safe fn xp_reader_font_id() -> i32;
}

/// The family is borrowed from the live record until the next settings edit.
pub(super) fn snapshot(_resolve: bool) -> XpEpubSettings {
    let r = record();
    XpEpubSettings {
        #[cfg(feature = "sd-font-catalog")]
        font: 0,
        #[cfg(not(feature = "sd-font-catalog"))]
        font: if _resolve { xp_reader_font_id() } else { 0 },
        orientation: r.get(at::orientation),
        font_size: r.get(at::fontPointSize),
        line_spacing: r.get(at::lineSpacing),
        alignment: r.get(at::paragraphAlignment),
        focus_reading: r.get(at::focusReadingEnabled),
        screen_margin: r.get(at::screenMargin),
        text_aa: r.get(at::textAntiAliasing),
        embedded_style: r.get(at::embeddedStyle),
        remove_read_recents: r.get(at::removeReadBooksFromRecents),
        move_finished: r.get(at::moveFinishedToReadFolder),
        menu_style: r.get(at::readerMenuStyle),
        long_menu: r.get(at::longPressMenuFunction),
        long_button: r.get(at::longPressButtonBehavior),
        short_power: r.get(at::shortPwrBtn),
        tilt: r.get(at::tiltPageTurn),
        touch_controls: r.get(at::touchReaderControls),
        page_gesture: r.get(at::pageTurnGesture),
        previous_gesture: r.get(at::previousPageGesture),
        show_menu: r.get(at::showReaderMenu),
        back_to_browser: r.get(at::backShortToFileBrowser),
        screen_inverted: r.get(at::screenInverted),
        ble_enabled: r.get(BLE_ENABLED),
        dictionary_available: u8::from(r.get(at::dictionaryName) != 0),
        refresh_frequency: r.get(at::refreshFrequency),
        font_family: Text::from_bytes(r.text(at::sdFontFamilyName, 32)),
    }
}

// Font resolution can change the record. Read the layout bytes afterwards.
pub(super) fn spec(font: i32, compression: f32, width: u16, height: u16) -> XpEpubRenderSpec {
    let r = record();
    let embedded_style = u8::from(r.get(at::embeddedStyle) != 0);
    let publisher_fonts = if cfg!(feature = "vector-fonts") && embedded_style != 0 {
        match r.get(at::publisherFonts) {
            mode @ 0..=2 => mode,
            _ => 0,
        }
    } else {
        0
    };
    XpEpubRenderSpec {
        font,
        compression,
        width,
        height,
        paragraph_spacing: u8::from(r.get(at::extraParagraphSpacing) != 0),
        paragraph_indent: r.get(at::paragraphIndentSpaces),
        character_spacing: r.get(at::characterSpacing).wrapping_sub(2) as i8,
        word_spacing_percent: r.get(at::wordSpacing),
        alignment: r.get(at::paragraphAlignment),
        hyphenation: u8::from(r.get(at::hyphenationEnabled) != 0),
        embedded_style,
        images: r.get(at::imageRendering),
        focus_reading: u8::from(r.get(at::focusReadingEnabled) != 0),
        publisher_fonts,
    }
}

impl XpEpubLeaves {
    pub(super) fn settings_orientation(&self, value: u8) {
        record().set(at::orientation, value);
    }
    pub(super) fn settings_font_size(&self, value: u8) {
        record().set(at::fontPointSize, value);
    }
    pub(super) fn settings_line_spacing(&self, value: u8) {
        record().set(at::lineSpacing, value);
    }
    pub(super) fn settings_alignment(&self, value: u8) {
        record().set(at::paragraphAlignment, value);
    }
    pub(super) fn settings_focus_reading(&self, value: u8) {
        record().set(at::focusReadingEnabled, value);
    }
    pub(super) fn settings_inversion(&self, value: u8) {
        record().set(at::screenInverted, value);
    }
    pub(super) fn settings_ble_enabled(&self, value: u8) {
        record().set(BLE_ENABLED, value);
    }
}
