// Frozen shipping sampler from 932e8e317. Use a private table to preserve its signatures.
struct NativeSettings {
  void (*settings_snapshot)(uint8_t resolve_font, XpEpubSettings* out);
  void (*settings_render_spec)(uint16_t width, uint16_t height, XpEpubRenderSpec* out);
  void (*settings_orientation)(uint8_t value);
  void (*settings_font_size)(uint8_t value);
  void (*settings_line_spacing)(uint8_t value);
  void (*settings_alignment)(uint8_t value);
  void (*settings_focus_reading)(uint8_t value);
  void (*settings_inversion)(uint8_t value);
  void (*settings_ble_enabled)(uint8_t value);
};
static const NativeSettings leaves{
    .settings_snapshot =
        [](uint8_t resolveFont, XpEpubSettings* out) {
          const auto& settings = SETTINGS;
#if defined(XP_SD_FONT_CATALOG) && !defined(XP_APP_TEST)
          const int font = 0;
#else
          const int font = resolveFont ? settings.getReaderFontId() : 0;
#endif
          *out = {.font = font,
                  .orientation = settings.orientation,
                  .font_size = settings.fontPointSize,
                  .line_spacing = settings.lineSpacing,
                  .alignment = settings.paragraphAlignment,
                  .focus_reading = settings.focusReadingEnabled,
                  .screen_margin = settings.screenMargin,
                  .text_aa = settings.textAntiAliasing,
                  .embedded_style = settings.embeddedStyle,
                  .remove_read_recents = settings.removeReadBooksFromRecents,
                  .move_finished = settings.moveFinishedToReadFolder,
                  .menu_style = settings.readerMenuStyle,
                  .long_menu = settings.longPressMenuFunction,
                  .long_button = settings.longPressButtonBehavior,
                  .short_power = settings.shortPwrBtn,
                  .tilt = settings.tiltPageTurn,
                  .touch_controls = settings.touchReaderControls,
                  .page_gesture = settings.pageTurnGesture,
                  .previous_gesture = settings.previousPageGesture,
                  .show_menu = settings.showReaderMenu,
                  .back_to_browser = settings.backShortToFileBrowser,
                  .screen_inverted = settings.screenInverted,
                  .ble_enabled = settings.ble.enabled,
                  .dictionary_available = static_cast<uint8_t>(settings.dictionaryName[0] != '\0'),
                  .refresh_frequency = settings.refreshFrequency,
                  .font_family = text(settings.sdFontFamilyName)};
        },
    .settings_render_spec =
        [](uint16_t width, uint16_t height, XpEpubRenderSpec* out) {
#ifdef XP_APP_TEST
          const auto spec = SETTINGS.readerRenderSpec(width, height);
          *out = {.font = spec.fontId,
                  .compression = spec.lineCompression,
                  .width = spec.viewportWidth,
                  .height = spec.viewportHeight,
                  .paragraph_spacing = spec.extraParagraphSpacing,
                  .paragraph_indent = spec.paragraphIndentSpaces,
                  .character_spacing = spec.characterSpacing,
                  .word_spacing_percent = spec.wordSpacingPercent,
                  .alignment = spec.paragraphAlignment,
                  .hyphenation = spec.hyphenationEnabled,
                  .embedded_style = spec.embeddedStyle,
                  .images = SETTINGS.imageRendering,
                  .focus_reading = spec.focusReadingEnabled,
                  .publisher_fonts = static_cast<uint8_t>(spec.publisherFonts)};
#else
          const auto& settings = SETTINGS;
          *out = {.font = 0,
                  .compression = 0,
                  .width = width,
                  .height = height,
                  .paragraph_spacing = static_cast<uint8_t>(settings.extraParagraphSpacing),
                  .paragraph_indent = settings.paragraphIndentSpaces,
                  .character_spacing = settings.getCharacterSpacing(),
                  .word_spacing_percent = settings.wordSpacing,
                  .alignment = settings.paragraphAlignment,
                  .hyphenation = static_cast<uint8_t>(settings.hyphenationEnabled),
                  .embedded_style = static_cast<uint8_t>(settings.embeddedStyle),
                  .images = settings.imageRendering,
                  .focus_reading = static_cast<uint8_t>(settings.focusReadingEnabled),
                  .publisher_fonts = 0};
#if CROSSPOINT_VECTOR_FONTS
          out->publisher_fonts = settings.publisherFonts;
#endif
#endif
        },
    .settings_orientation = [](uint8_t value) { SETTINGS.orientation = value; },
    .settings_font_size = [](uint8_t value) { SETTINGS.fontPointSize = value; },
    .settings_line_spacing = [](uint8_t value) { SETTINGS.lineSpacing = value; },
    .settings_alignment = [](uint8_t value) { SETTINGS.paragraphAlignment = value; },
    .settings_focus_reading = [](uint8_t value) { SETTINGS.focusReadingEnabled = value; },
    .settings_inversion = [](uint8_t value) { SETTINGS.screenInverted = value; },
    .settings_ble_enabled = [](uint8_t value) { SETTINGS.ble.enabled = value; },
};
