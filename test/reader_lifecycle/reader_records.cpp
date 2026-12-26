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
extern "C" void rotate(uint8_t current, uint8_t desired);
extern "C" void bluetooth();
extern "C" void apply_text();

static std::string calls;
static bool changeDuringLookup;
extern "C" void reload() { calls += 'R'; }
extern "C" void event(uint8_t code) { calls += code; }
extern "C" void touch_input(uint8_t controls, uint8_t next, uint8_t previous) {
  calls += 'T';
  assert(controls == SETTINGS.touchReaderControls && next == SETTINGS.pageTurnGesture &&
         previous == SETTINGS.previousPageGesture);
}
extern "C" void set_orientation(uint8_t value) {
  calls += 'W';
  leaves.settings_orientation(value);
}
extern "C" void set_ble(uint8_t value) {
  calls += 'B';
  leaves.settings_ble_enabled(value);
}
static uint8_t savedOrientation, savedBle;
extern "C" void save() {
  calls += 'V';
  savedOrientation = SETTINGS.orientation;
  savedBle = SETTINGS.ble.enabled;
}
extern "C" void snapshot(uint8_t resolve, XpEpubSettings* out) {
  assert(resolve <= 1);
  calls += resolve ? 'S' : 's';
  leaves.settings_snapshot(resolve, out);
}
extern "C" void render(uint16_t width, uint16_t height, XpEpubRenderSpec* out) {
  calls += 'R';
  leaves.settings_render_spec(width, height, out);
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
  const std::string resolved = s.sdFontFamilyName[0] ? "SL" : "S";
  const int font = catalogFont;
#else
  const std::string resolved = "SF";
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
    calls.clear();
    XpEpubSettings value{};
    sample(&value, resolve);
    assert(calls == (resolve ? resolved : "s"));
    assert(value.font == (resolve ? font : 0));
    assert(value.orientation == s.orientation);
    assert(value.font_size == s.fontPointSize);
    assert(value.line_spacing == s.lineSpacing);
    assert(value.alignment == s.paragraphAlignment);
    assert(value.focus_reading == s.focusReadingEnabled);
    assert(value.screen_margin == s.screenMargin);
    assert(value.text_aa == s.textAntiAliasing);
    assert(value.embedded_style == s.embeddedStyle);
    assert(value.remove_read_recents == s.removeReadBooksFromRecents);
    assert(value.move_finished == s.moveFinishedToReadFolder);
    assert(value.menu_style == s.readerMenuStyle);
    assert(value.long_menu == s.longPressMenuFunction);
    assert(value.long_button == s.longPressButtonBehavior);
    assert(value.short_power == s.shortPwrBtn);
    assert(value.tilt == s.tiltPageTurn);
    assert(value.touch_controls == s.touchReaderControls);
    assert(value.page_gesture == s.pageTurnGesture);
    assert(value.previous_gesture == s.previousPageGesture);
    assert(value.show_menu == s.showReaderMenu);
    assert(value.back_to_browser == s.backShortToFileBrowser);
    assert(value.screen_inverted == s.screenInverted);
    assert(value.ble_enabled == s.ble.enabled);
    assert(value.dictionary_available == (s.dictionaryName[0] != '\0'));
    assert(value.refresh_frequency == s.refreshFrequency);
    assert(value.font_family.data == reinterpret_cast<const uint8_t*>(s.sdFontFamilyName));
    assert(value.font_family.len == strlen(s.sdFontFamilyName));
  }
  calls.clear();
  XpEpubRenderSpec page{};
  spec(&page, 479, 703);
  assert(calls == resolved + "R");
  assert(page.font == font && page.compression == compression);
  assert(page.width == 479 && page.height == 703);
  assert(page.paragraph_spacing == (s.extraParagraphSpacing != 0));
  assert(page.paragraph_indent == s.paragraphIndentSpaces);
  assert(page.character_spacing == spacing);
  assert(page.word_spacing_percent == s.wordSpacing);
  assert(page.alignment == s.paragraphAlignment);
  assert(page.hyphenation == (s.hyphenationEnabled != 0));
  assert(page.embedded_style == (s.embeddedStyle != 0));
  assert(page.images == s.imageRendering);
  assert(page.focus_reading == (s.focusReadingEnabled != 0));
  assert(page.publisher_fonts == (CROSSPOINT_VECTOR_FONTS ? publisher : 0));
  assert(memcmp(before.data(), &s, sizeof(s)) == 0);
}

// Include unrelated fields in the comparison, in particular the rest of BLE.
static void writeByte(void (*write)(uint8_t), uint8_t& field, uint8_t value) {
  auto& s = SETTINGS;
  for (uint8_t next : {uint8_t{0xa5}, value}) {
    std::array<unsigned char, sizeof(s)> expected;
    const auto previous = field;
    field = next;
    memcpy(expected.data(), &s, sizeof(s));
    field = previous;
    write(next);
    assert(memcmp(expected.data(), &s, sizeof(s)) == 0);
  }
}

int main() {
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

  writeByte(leaves.settings_orientation, s.orientation, 1);
  writeByte(leaves.settings_font_size, s.fontPointSize, 18);
  writeByte(leaves.settings_line_spacing, s.lineSpacing, 6);
  writeByte(leaves.settings_alignment, s.paragraphAlignment, 0);
  writeByte(leaves.settings_focus_reading, s.focusReadingEnabled, 0);
  writeByte(leaves.settings_inversion, s.screenInverted, 1);
  writeByte(leaves.settings_ble_enabled, s.ble.enabled, 0);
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

  // s reads, brackets hold the resource lock, C caches the position,
  // W/B write, V saves, O rotates, D drops the section, +/- change radio state.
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
  assert(calls == "s[CsWVsOD]" && savedOrientation == 2 && s.orientation == 2);
  calls.clear();
  bluetooth();
  assert(calls == "sBV+" && savedBle == 1 && s.ble.enabled == 1);
  calls.clear();
  bluetooth();
  assert(calls == "sB-V" && savedBle == 0 && s.ble.enabled == 0);
}
