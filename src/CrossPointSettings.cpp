#include "CrossPointSettings.h"

#include <BlePageTurnerJson.h>
#include <BoardConfig.h>
#include <I18n.h>
#include <Logging.h>
#include <ObfuscationUtils.h>
#include <StoreBridge.h>

#include <algorithm>
#include <cstring>
#include <iterator>
#include <limits>
#include <string>

#include "I18nKeys.h"
#include "ReaderFontSizes.h"
#include "SettingsList.h"
#include "fontIds.h"
#include "util/ParagraphIndentMigration.h"
#include "util/PluginLocations.h"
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

namespace {
XpStoreSettings fields(CrossPointSettings& s) {
  return {{&s.frontButtonBack, &s.frontButtonConfirm, &s.frontButtonLeft, &s.frontButtonRight},
          &s.fontFamily,
          &s.fontPointSize,
          &s.longPressMenuFunction,
          &s.shortPwrBtn,
          &s.language,
          &s.keyboardLayouts,
          &s.pluginsEnabled,
          &s.paragraphIndentSpaces,
          &s.extraParagraphSpacing,
          &s.touchReaderControls,
          &s.pageTurnGesture,
          &s.previousPageGesture,
          &s.sleepTimeoutMinutes,
          &s.homeButtonLongPressAction,
          reinterpret_cast<uint8_t*>(s.sdFontFamilyName),
          sizeof(s.sdFontFamilyName),
          reinterpret_cast<uint8_t*>(s.dictionaryName),
          sizeof(s.dictionaryName),
          nullptr,
          nullptr,
          nullptr,
          BoardConfig::hasHomeKey(),
          CrossPointSettings::LONG_PRESS_MENU_FUNCTION_COUNT,
          CrossPointSettings::SHORT_PWRBTN_COUNT,
          &s.doublePwrBtn,
          CrossPointSettings::defaultDoublePwrBtn(),
          &s.sideButtonFollowOrientation,
          BoardConfig::hasHorizontalKeys(),
          reinterpret_cast<uint8_t*>(s.uiFontFamilyName),
          sizeof(s.uiFontFamilyName)};
}

XpStoreSettings view(CrossPointSettings& s) {
  auto result = fields(s);
  result.plugins_installed = PluginLocations::anyPluginInstalledOnDisk;
  result.language_code = [](uint8_t language) -> XpStoreBytes {
    const char* code = language < getLanguageCount() ? LANGUAGE_CODES[language] : "EN";
    return {reinterpret_cast<const uint8_t*>(code), strlen(code)};
  };
  result.language_from_code = [](const uint8_t* code) {
    return static_cast<uint8_t>(I18n::languageFromCode(reinterpret_cast<const char*>(code)));
  };
  return result;
}

struct SaveFields {
  XpSettingsValue* out;
  size_t capacity;
  size_t count = 0;

  static void collect(void* ctx, SettingInfo& info) {
    if (!info.key || (!info.valuePtr && !info.stringOffset)) return;
    auto& list = *static_cast<SaveFields*>(ctx);
    if (list.count >= list.capacity || info.obfuscated) {
      list.count = SIZE_MAX;
      return;
    }
    static_assert(sizeof(CrossPointSettings) <= UINT16_MAX);
    const auto base = reinterpret_cast<uintptr_t>(&SETTINGS);
    const size_t offset =
        info.stringOffset ? info.stringOffset : reinterpret_cast<uintptr_t>(&(SETTINGS.*info.valuePtr)) - base;
    list.out[list.count++] = {info.key, static_cast<uint16_t>(offset), info.stringOffset != 0};
  }
};

struct FieldCodec {
  std::string decoded;
  String encoded;
  XpSettingCodec ops() {
    return {this,
            [](void* ctx, XpStoreBytes value, size_t limit, uint32_t* status) {
              auto& self = *static_cast<FieldCodec*>(ctx);
              bool ok = false, tooLong = false;
              self.decoded =
                  obfuscation::deobfuscateFromBase64(reinterpret_cast<const char*>(value.data), limit, &ok, &tooLong);
              *status = static_cast<uint32_t>(ok) | (static_cast<uint32_t>(tooLong) << 1);
              return store_bridge::bytes(self.decoded);
            },
            [](void* ctx, const uint8_t* value) -> XpStoreBytes {
              auto& self = *static_cast<FieldCodec*>(ctx);
              self.encoded = obfuscation::obfuscateToBase64(reinterpret_cast<const char*>(value));
              return store_bridge::encodedBytes(*value != 0, self.encoded);
            },
            [](void*, uint32_t event, const char* key) {
              if (event == 1) LOG_ERR("CPS", "Misconfigured SettingInfo: stringMaxLen is 0 for key '%s'", key);
              if (event == 2) LOG_ERR("CPS", "Oversized obfuscated value for key '%s'", key);
            }};
  }
};

bool transferSetting(CrossPointSettings& settings, const SettingInfo& info, const XpStoreJsonOps& json, bool save) {
  FieldCodec codec;
  const auto codecOps = codec.ops();
  const XpSettingField field{info.key,
                             info.valuePtr ? &(settings.*info.valuePtr) : nullptr,
                             info.stringOffset ? reinterpret_cast<uint8_t*>(&settings) + info.stringOffset : nullptr,
                             info.stringMaxLen,
                             static_cast<uint32_t>(info.type),
                             info.valueRange.min,
                             info.type == SettingType::ENUM     ? static_cast<uint8_t>(info.enumLabels().size())
                             : info.type == SettingType::TOGGLE ? uint8_t{2}
                                                                : info.valueRange.max,
                             info.obfuscated};
  return xp_setting_field(&field, &json, &codecOps, save);
}
}  // namespace

const XpSettingsStorage XP_SETTINGS_STORAGE = {
    [](void* storage, XpStoreSink* sink, XpStorePersistOps* file) {
      SETTINGS.beginReaderSave(CrossPointSettings::getFilePath(), storage, sink, file);
    },
    [](XpSettingsValue* out, size_t capacity, XpStoreSettings* settings, const uint8_t** base, const void** ble) {
      *settings = fields(SETTINGS);
      *base = reinterpret_cast<const uint8_t*>(&SETTINGS);
      *ble = &SETTINGS.ble;
      SaveFields list{out, capacity};
      forEachStoredSetting(SaveFields::collect, &list);
      return list.count;
    },
    [](void* storage, bool ok) {
      if (!ok) LOG_ERR("PERSIST", "Failed to write %s", CrossPointSettings::getFilePath());
      PersistableStoreBase::endReaderSave(storage);
    }};

void CrossPointSettings::toJson(const XpStoreJsonOps& doc) const {
  auto& self = const_cast<CrossPointSettings&>(*this);
  const auto& ops = doc;
  bool familyWritten = false;
  auto visit = [&](const SettingInfo& info) {
    if (info.valuePtr == &CrossPointSettings::fontFamily) {
      familyWritten = true;
      const auto key = store_bridge::rootKey("fontFamily");
      ops.put(ops.ctx, &key, XP_JSONWRITE_NUMBER, 1, {});
    } else {
      transferSetting(self, info, ops, true);
    }
  };
  forEachBaseSetting(visit);
  const auto settings = view(self);
  xp_settings_tail(&settings, &ops, true, familyWritten);
  bleturner::writeJson(ble, doc);
}
bool CrossPointSettings::fromJson(const XpStoreJsonOps& doc) {
  const auto& ops = doc;
  bool needsResave = false;
  auto visit = [&](const SettingInfo& info) { needsResave |= transferSetting(*this, info, ops, false); };
  forEachBaseSetting(visit);
  const auto settings = view(*this);
  needsResave |= xp_settings_tail(&settings, &ops, false, false);
  // "lineSpacing" saves predate the 1.0 option: Tight/Normal/Wide/Extra Wide (0..3) become 1.1..1.45.
  const auto height = store_bridge::rootKey("lineHeight");
  const auto spacing = store_bridge::rootKey("lineSpacing");
  if (doc.number(doc.ctx, &height, XP_JSONQUERY_NULL, 0) && doc.number(doc.ctx, &spacing, XP_JSONQUERY_ISU8, 0)) {
    const auto legacyValue = doc.number(doc.ctx, &spacing, XP_JSONQUERY_U8, 0);
    lineSpacing = legacyValue + 1 < LINE_COMPRESSION_COUNT ? static_cast<uint8_t>(legacyValue + 1) : LINE_SPACING_120;
    needsResave = true;
  }
  if (!bleturner::readJson(ble, doc)) needsResave = true;
  if (needsResave) {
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
  if (sdFontFamilyName[0] != '\0' && sdFontIdResolver) {
    int id = sdFontIdResolver(sdFontResolverCtx, sdFontFamilyName, pointSize);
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
