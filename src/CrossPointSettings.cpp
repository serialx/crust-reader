#include "CrossPointSettings.h"

#include <BoardConfig.h>
#include <Logging.h>
#include <SdCardFontSystem.h>
#include <StoreBridge.h>

#include <iterator>

#include "ReaderFontSizes.h"
#include "fontIds.h"
#include "util/PowerButtonInput.h"

bool CrossPointSettings::fadingFixSupported() {
  const auto board = BoardConfig::ACTIVE.board;
  return board == BoardConfig::Board::XteinkX4 || board == BoardConfig::Board::XteinkX3 ||
         board == BoardConfig::Board::XteinkX3Uc8279;
}

bool CrossPointSettings::hasPowerDoubleClick() {
  return BoardConfig::ACTIVE.inputStyle != BoardConfig::InputStyle::DigitalConfirmPowerHold;
}

uint8_t CrossPointSettings::defaultDoublePwrBtn() {
  return (BoardConfig::isX4Pro() || BoardConfig::isEegoA4()) ? PWR_FRONTLIGHT : IGNORE;
}

uint16_t CrossPointSettings::getPowerButtonDuration() const {
  if (shortPwrBtn == CrossPointSettings::SHORT_PWRBTN::SLEEP) return 10;
  // EEGO A4: the hold must last 400 ms longer.
  return PowerButtonInput::LONG_PRESS_MS + (BoardConfig::isEegoA4() ? 400 : 0);
}

// Preserve the existing String allocation and failure point for each span.
// Rust copies the settings bytes into the reserved tail before the next append.
static uint8_t* settingsSpan(void* ctx, size_t size) {
  static constexpr char empty[128]{};
  auto& bytes = *static_cast<String*>(ctx);
  const size_t start = bytes.length();
  if (!size || size > sizeof(empty) || !bytes.concat(empty, size)) return nullptr;
  return reinterpret_cast<uint8_t*>(&bytes[start]);
}

extern "C" {
XpSettingsSpan xp_settings_save_begin(void* slot, XpStoreSink* sink, XpStorePersistOps* file) {
  SETTINGS.beginReaderSave(CrossPointSettings::getFilePath(), slot, sink, file);
  return settingsSpan;
}
void xp_settings_save_end(void* slot, bool ok) {
  if (!ok) LOG_ERR("PERSIST", "Failed to write %s", CrossPointSettings::getFilePath());
  PersistableStoreBase::endReaderSave(slot);
}
}

// The only instance is the one that xp_settings_record() lends.
void CrossPointSettings::toJson(const XpStoreJsonOps& doc) { xp_settings_write(&doc, settingsSpan); }
bool CrossPointSettings::fromJson(const XpStoreJsonOps& doc) {
  if (xp_settings_read(&doc)) {
    LOG_DBG("CPS", "Resaving settings to update format");
    requestResave();
  }
  LOG_DBG("CPS", "Settings loaded from file");
  return true;
}

CrossPointSettings::StatusBarSpec CrossPointSettings::statusBarSpec() const {
  StatusBarSpec spec;
  spec.showChapterPageCount = statusBarChapterPageCount != 0;
  spec.showBookProgressPercent = statusBarBookProgressPercentage != 0;
  spec.titleMode = statusBarTitle;
  spec.showBattery = statusBarBattery != 0;
  spec.showBatteryPercent = hideBatteryPercentage == HIDE_NEVER;
  spec.clockMode = statusBarClock;
  spec.clock12h = clockFormat == 1;
  spec.progressBarMode = statusBarProgressBar;
  spec.progressBarHeightPx =
      statusBarProgressBar != HIDE_PROGRESS ? static_cast<uint8_t>((statusBarProgressBarThickness + 1) * 2) : 0;
  spec.xtcMode = xtcStatusBarMode;
  return spec;
}

ReaderRenderSpec CrossPointSettings::readerRenderSpec(const uint16_t viewportWidth,
                                                      const uint16_t viewportHeight) const {
  ReaderRenderSpec spec;
  spec.fontId = getReaderFontId();
  spec.lineCompression = getReaderLineCompression();
  spec.characterSpacing = getCharacterSpacing();
  spec.wordSpacingPercent = wordSpacing;
  spec.extraParagraphSpacing = extraParagraphSpacing != 0;
  spec.paragraphIndentSpaces = paragraphIndentSpaces;
  spec.paragraphAlignment = paragraphAlignment;
  spec.viewportWidth = viewportWidth;
  spec.viewportHeight = viewportHeight;
  spec.hyphenationEnabled = hyphenationEnabled != 0;
  spec.embeddedStyle = embeddedStyle != 0;
  spec.imageRendering = imageRendering == IMAGES_DISPLAY_BW ? static_cast<uint8_t>(IMAGES_DISPLAY) : imageRendering;
  spec.focusReadingEnabled = focusReadingEnabled != 0;
#if CROSSPOINT_VECTOR_FONTS
  if (spec.embeddedStyle && publisherFonts <= static_cast<uint8_t>(PublisherFonts::All)) {
    spec.publisherFonts = static_cast<PublisherFonts>(publisherFonts);
  }
#endif
  return spec;
}

float CrossPointSettings::getReaderLineCompression() const {
  return xp_setting_line_compression(sdFontFamilyName[0] != 0, lineSpacing);
}

int CrossPointSettings::getRefreshFrequency() const { return xp_setting_refresh(refreshFrequency); }

void CrossPointSettings::clearSdFontFamily() {
  resetSdFontFamily();
  saveToFile();
}
void CrossPointSettings::resetSdFontFamily() {
  sdFontFamilyName[0] = '\0';
  fontPointSize =
      snapToNearestPointSize(BUILTIN_READER_POINT_SIZES, std::size(BUILTIN_READER_POINT_SIZES), fontPointSize);
}

int CrossPointSettings::getReaderFontId() const { return getReaderFontId(fontPointSize); }

int CrossPointSettings::getReaderFontId(uint8_t pointSize) const {
  // Check SD card font first
  if (sdFontFamilyName[0] != '\0' && readerFonts) {
    const int id = readerFonts->resolveFontId(sdFontFamilyName, pointSize);
    if (id != 0) return id;
    // Fall through to built-in if SD font not found
  }

  // A built-in family only exists at BUILTIN_READER_POINT_SIZES, so a size
  // carried over from an SD family may not be one of them. ensureLoaded()
  // normally persists the snap; snap again here (without allocating — this runs
  // in the page render loop) so rendering is correct even before it has run.
  const uint8_t pt =
      snapToNearestPointSize(BUILTIN_READER_POINT_SIZES, std::size(BUILTIN_READER_POINT_SIZES), pointSize);
  switch (pt) {
    case 12:
      return NOTOSANS_12_FONT_ID;
    case 16:
      return NOTOSANS_16_FONT_ID;
    case 18:
      return NOTOSANS_18_FONT_ID;
    case 14:
    default:
      return NOTOSANS_14_FONT_ID;
  }
}
