// J5A reader observations. Compare named fields rather than ABI padding.
// Keep the expectations independent of the settings offsets and leaf table.
#include <xp_epub_session.h>

#include <array>
#include <cassert>
#include <cstring>
#include <string>

#include "SettingsBoard.inc"
#include "reader_leaves.inc"

extern "C" void sample(XpEpubSettings*, bool resolve);
extern "C" void spec(XpEpubRenderSpec*, uint16_t width, uint16_t height);
extern "C" void initial();
extern "C" void definition(bool home, bool panel);
extern "C" void test_settings();

static std::string calls;
static bool changeDuringLookup;
extern "C" void reload() { calls += 'R'; }
extern "C" void event(uint8_t code) { calls += code; }
extern "C" void touch_input(uint8_t controls, uint8_t next, uint8_t previous) {
  calls += 'T';
  assert(controls == SETTINGS.touchReaderControls && next == SETTINGS.pageTurnGesture &&
         previous == SETTINGS.previousPageGesture);
}
extern "C" uint8_t* observed_record() {
  calls += 's';
  return xp_settings_record();
}
static uint8_t savedOrientation, savedBle;
extern "C" void save() {
  calls += 'V';
  savedOrientation = SETTINGS.orientation;
  savedBle = SETTINGS.ble.enabled;
}
extern "C" void orientation(uint8_t value) {
  calls += 'O';
  assert(value == SETTINGS.orientation);
}
extern "C" int lookup(const uint8_t* family, size_t len) {
  calls += 'L';
  if (changeDuringLookup) SETTINGS.imageRendering = 3;
  const std::string name(reinterpret_cast<const char*>(family), len);
  assert(name == SETTINGS.sdFontFamilyName);
  return name == "Loaded" ? 733 : 0;
}
int CrossPointSettings::getReaderFontId() const {
  calls += 'F';
  if (changeDuringLookup) SETTINGS.imageRendering = 3;
  return 800 + fontPointSize;
}

static void observe(int catalogFont, float compression, int spacing, uint8_t publisher) {
  const auto& s = SETTINGS;
  std::array<unsigned char, sizeof(s)> before;
  memcpy(before.data(), &s, sizeof(s));
#ifdef XP_SD_FONT_CATALOG
  const std::string resolved = s.sdFontFamilyName[0] ? "sL" : "s";
  const int font = catalogFont;
#else
  const std::string resolved = "sF";
  const int font = 800 + s.fontPointSize;
#endif
  calls.clear();
  initial();
  assert(calls == "sO");
  calls.clear();
  definition(true, true);
  definition(false, true);
  definition(false, false);
  assert(calls == "HPsT");
  for (bool resolve : {false, true}) {
    XpEpubSettings native{};
    leaves.settings_snapshot(resolve, &native);
    calls.clear();
    XpEpubSettings value{};
    sample(&value, resolve);
    assert(calls == (resolve ? resolved : "s"));
    assert(value.font == (resolve ? font : 0));
    assert(value.orientation == native.orientation);
    assert(value.font_size == native.font_size);
    assert(value.line_spacing == native.line_spacing);
    assert(value.alignment == native.alignment);
    assert(value.focus_reading == native.focus_reading);
    assert(value.screen_margin == native.screen_margin);
    assert(value.text_aa == native.text_aa);
    assert(value.embedded_style == native.embedded_style);
    assert(value.remove_read_recents == native.remove_read_recents);
    assert(value.move_finished == native.move_finished);
    assert(value.menu_style == native.menu_style);
    assert(value.long_menu == native.long_menu);
    assert(value.long_button == native.long_button);
    assert(value.short_power == native.short_power);
    assert(value.tilt == native.tilt);
    assert(value.touch_controls == native.touch_controls);
    assert(value.page_gesture == native.page_gesture);
    assert(value.previous_gesture == native.previous_gesture);
    assert(value.show_menu == native.show_menu);
    assert(value.back_to_browser == native.back_to_browser);
    assert(value.screen_inverted == native.screen_inverted);
    assert(value.ble_enabled == native.ble_enabled);
    assert(value.dictionary_available == native.dictionary_available);
    assert(value.refresh_frequency == native.refresh_frequency);
    assert(value.font_family.data == reinterpret_cast<const uint8_t*>(s.sdFontFamilyName));
    assert(value.font_family.len == strlen(s.sdFontFamilyName));
  }
  calls.clear();
  XpEpubRenderSpec page{}, native{};
  leaves.settings_render_spec(479, 703, &native);
  spec(&page, 479, 703);
  assert(calls == resolved + "s");
  assert(page.font == font && page.compression == compression);
  assert(page.width == 479 && page.height == 703);
  assert(page.paragraph_spacing == (native.paragraph_spacing != 0));
  assert(page.paragraph_indent == native.paragraph_indent);
  assert(page.character_spacing == native.character_spacing && page.character_spacing == spacing);
  assert(page.word_spacing_percent == native.word_spacing_percent);
  assert(page.alignment == native.alignment);
  assert(page.hyphenation == (native.hyphenation != 0));
  assert(page.embedded_style == (native.embedded_style != 0));
  assert(page.images == native.images);
  assert(page.focus_reading == (native.focus_reading != 0));
  assert(page.publisher_fonts == (CROSSPOINT_VECTOR_FONTS ? publisher : 0));
  assert(memcmp(before.data(), &s, sizeof(s)) == 0);
}

// Include unrelated fields in the comparison, in particular the rest of BLE.
using Setter = void (*)(uint8_t, uint8_t);
static void writeByte(Setter set_byte, uint8_t slot, void (*write)(uint8_t), uint8_t& field, uint8_t value) {
  auto& s = SETTINGS;
  for (uint8_t next : {uint8_t{0xa5}, value}) {
    std::array<unsigned char, sizeof(s)> expected;
    const auto previous = field;
    field = next;
    memcpy(expected.data(), &s, sizeof(s));
    field = previous;
    write(next);
    assert(memcmp(expected.data(), &s, sizeof(s)) == 0);
    field = previous;
    calls.clear();
    set_byte(slot, next);
    assert(calls == "s");
    assert(memcmp(expected.data(), &s, sizeof(s)) == 0);
  }
}

int main() { test_settings(); }

extern "C" void exercise(Setter set_byte, void (*rotate)(uint8_t, uint8_t), void (*apply_text)(), void (*bluetooth)()) {
  auto& s = SETTINGS;
  // Distinct bytes expose aliases, including raw vs normalized booleans.
  s.orientation = 3;
  s.fontPointSize = 15;
  s.lineSpacing = 0;
  s.paragraphAlignment = 2;
  s.focusReadingEnabled = 4;
  s.screenMargin = 28;
  s.textAntiAliasing = 5;
  s.embeddedStyle = 6;
  s.removeReadBooksFromRecents = 7;
  s.moveFinishedToReadFolder = 8;
  s.readerMenuStyle = 9;
  s.longPressMenuFunction = 10;
  s.longPressButtonBehavior = 11;
  s.shortPwrBtn = 12;
  s.tiltPageTurn = 13;
  s.touchReaderControls = 14;
  s.pageTurnGesture = 16;
  s.previousPageGesture = 17;
  s.showReaderMenu = 18;
  s.backShortToFileBrowser = 19;
  s.screenInverted = 20;
  s.ble.enabled = 21;
  s.refreshFrequency = 22;
  s.extraParagraphSpacing = 23;
  s.paragraphIndentSpaces = 24;
  s.characterSpacing = 0;
  s.wordSpacing = 135;
  s.hyphenationEnabled = 25;
  s.imageRendering = 3;
  s.publisherFonts = 2;
  strcpy(s.dictionaryName, "Dict");
  s.sdFontFamilyName[0] = '\0';
  observe(205, 1.0f, -2, 2);

  writeByte(set_byte, 0, leaves.settings_orientation, s.orientation, 1);
  writeByte(set_byte, 1, leaves.settings_font_size, s.fontPointSize, 18);
  writeByte(set_byte, 2, leaves.settings_line_spacing, s.lineSpacing, 6);
  writeByte(set_byte, 3, leaves.settings_alignment, s.paragraphAlignment, 0);
  writeByte(set_byte, 4, leaves.settings_focus_reading, s.focusReadingEnabled, 0);
  writeByte(set_byte, 5, leaves.settings_inversion, s.screenInverted, 1);
  writeByte(set_byte, 6, leaves.settings_ble_enabled, s.ble.enabled, 0);
  s.dictionaryName[0] = '\0';
  strcpy(s.sdFontFamilyName, "Loaded");
  s.characterSpacing = 4;
  s.imageRendering = 1;
  s.publisherFonts = 3;
  s.refreshFrequency = 1;
  s.touchReaderControls = 0;
  s.pageTurnGesture = 3;
  s.previousPageGesture = 2;
  s.hyphenationEnabled = 0;
  observe(733, 1.75f, 2, 0);

  strcpy(s.sdFontFamilyName, ".123456789012345678901234567890");
  s.characterSpacing = 2;
  s.extraParagraphSpacing = 0;
  s.lineSpacing = 255;
  s.publisherFonts = 1;
  s.embeddedStyle = 0;
  observe(413, 1.2f, 0, 0);
  s.embeddedStyle = 1;
  s.sdFontFamilyName[0] = '\0';
  observe(413, 1.2f, 0, 1);

  s.orientation = 0;
  s.publisherFonts = 0;
  s.characterSpacing = 255;
  s.dictionaryName[0] = static_cast<char>(0xff);
  s.screenInverted = 0;
  s.ble.enabled = 1;
  observe(413, 1.2f, -3, 0);
  s.orientation = 1;
  s.ble.enabled = 0;
  strcpy(s.sdFontFamilyName, "Loaded");
  changeDuringLookup = true;
  XpEpubRenderSpec page{};
  spec(&page, 703, 479);
  assert(page.images == 3 && page.width == 703 && page.height == 479);
  changeDuringLookup = false;

  // s borrows the record, brackets hold the resource lock, C caches the position,
  // V saves, O rotates, D drops the section, +/- change radio state.
  calls.clear();
  apply_text();
  assert(calls == "[CD]V[R]");
  calls.clear();
  rotate(1, 1);
  assert(calls == "s");
  calls.clear();
  rotate(0, 1);
  assert(calls == "s[CssOD]");
  calls.clear();
  rotate(1, 2);
  assert(calls == "s[CssVsOD]" && savedOrientation == 2 && s.orientation == 2);
  calls.clear();
  bluetooth();
  assert(calls == "ssV+" && savedBle == 1 && s.ble.enabled == 1);
  calls.clear();
  bluetooth();
  assert(calls == "ss-V" && savedBle == 0 && s.ble.enabled == 0);
}
