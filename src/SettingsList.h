#pragma once

#include <BoardConfig.h>
#include <HalClock.h>
#include <HalFrontlight.h>
#include <HalTiltSensor.h>
#include <I18n.h>
#include <SdCardFontRegistry.h>
#include <VectorFontSupport.h>

#include <algorithm>
#include <cstring>
#include <iterator>
#include <string>
#include <vector>

#include "CrossPointSettings.h"
#include "HomeButtonSettings.h"
#include "KOReaderCredentialStore.h"
#include "ReaderFontSizes.h"
#include "activities/settings/SettingsActivity.h"
#include "components/UITheme.h"
#include "util/DictionaryRegistry.h"
#include "util/SlideSwitch.h"

#ifdef XP_SD_FONT_CATALOG
inline std::vector<std::string> copyFontFamilyNames(const XpSdChoices* choices) {
  std::vector<std::string> names;
  const size_t count = choices->count;
  names.reserve(count);
  for (size_t i = 0; i < count; ++i) {
    const auto* record =
        reinterpret_cast<const XpSdName*>(static_cast<const uint8_t*>(choices->names) + i * choices->stride);
    const char* text =
        record->capacity == 15 ? reinterpret_cast<const char*>(record->text.inline_bytes) : record->text.heap;
    names.emplace_back(text, record->length);
  }
  return names;
}
#endif

// Native UI owns labels and captured copies; Rust supplies ordered choices.
inline SettingInfo buildFontFamilySetting(const char* noto, const ReaderFontCatalog* registry
#ifdef XP_SD_FONT_CATALOG
                                          ,
                                          const XpSdChoices* choices
#endif
) {
  // Built-in font labels (StrId)
  std::vector<StrId> enumValues = {StrId::STR_NOTO_SANS};
  // Runtime string labels for SD card fonts
#ifdef XP_SD_FONT_CATALOG
  std::vector<std::string> enumStringValues = copyFontFamilyNames(choices);
#else
  std::vector<std::string> enumStringValues;
  if (registry) {
    const auto& families = registry->getFamilies();
    enumStringValues.reserve(families.size());
    std::transform(families.begin(), families.end(), std::back_inserter(enumStringValues),
                   [](const SdCardFontFamilyInfo& f) { return f.name; });
  }

#endif

  // Capture the SD font count for the lambdas
  const int sdFontCount = static_cast<int>(enumStringValues.size());

  // Total option count = built-in + SD card families
  // For the combined enumStringValues: we need all entries as strings (built-in names + SD names)
  // The render code checks enumStringValues first, then enumValues. So we build enumStringValues
  // with all options when SD fonts are present.
  std::vector<std::string> allStringValues;
  if (sdFontCount > 0) {
    allStringValues.push_back(noto);
    allStringValues.insert(allStringValues.end(), enumStringValues.begin(), enumStringValues.end());
  }

  SettingInfo s;
  s.nameId = StrId::STR_FONT_FAMILY;
  s.type = SettingType::ENUM;
  s.enumValues = std::move(enumValues);
  s.enumStringValues = std::move(allStringValues);
  s.key = "fontFamily";
  s.category = StrId::STR_CAT_READER;
  s.inTextSettings = true;  // matches the static font-family entry it replaces

  // Capture registry families by copy for the lambdas
#ifdef XP_SD_FONT_CATALOG
  std::vector<std::string> sdFamilyNames = copyFontFamilyNames(choices);
#else
  std::vector<std::string> sdFamilyNames;
  if (registry) {
    const auto& families = registry->getFamilies();
    sdFamilyNames.reserve(families.size());
    std::transform(families.begin(), families.end(), std::back_inserter(sdFamilyNames),
                   [](const SdCardFontFamilyInfo& f) { return f.name; });
  }

#endif

  s.valueGetter = [sdFamilyNames]() -> uint8_t {
    // If an SD card font is selected, find its index
    if (SETTINGS.sdFontFamilyName[0] != '\0') {
      const auto match = std::find(sdFamilyNames.begin(), sdFamilyNames.end(), SETTINGS.sdFontFamilyName);
      if (match != sdFamilyNames.end()) {
        return static_cast<uint8_t>(CrossPointSettings::BUILTIN_FONT_COUNT + (match - sdFamilyNames.begin()));
      }
      // SD font name not found in registry — fall through to built-in
    }
    return SETTINGS.fontFamily < CrossPointSettings::BUILTIN_FONT_COUNT ? SETTINGS.fontFamily : 0;
  };

  s.valueSetter = [sdFamilyNames](uint8_t v) {
    if (v < CrossPointSettings::BUILTIN_FONT_COUNT) {
      SETTINGS.fontFamily = v;
      SETTINGS.sdFontFamilyName[0] = '\0';
    } else {
      int sdIdx = v - CrossPointSettings::BUILTIN_FONT_COUNT;
      if (sdIdx < static_cast<int>(sdFamilyNames.size())) {
        strncpy(SETTINGS.sdFontFamilyName, sdFamilyNames[sdIdx].c_str(), sizeof(SETTINGS.sdFontFamilyName) - 1);
        SETTINGS.sdFontFamilyName[sizeof(SETTINGS.sdFontFamilyName) - 1] = '\0';
      }
    }
  };

  return s;
}

// Build the font size setting dynamically: the options are the point sizes the
// active family actually ships, so an SD family built at 10/12/14 offers three
// sizes and a family built at 8..18 offers six. The selected point size persists
// in SETTINGS.fontPointSize (saved/loaded manually in CrossPointSettings::
// toJson/fromJson — the generic loop skips dynamic entries), while the ENUM
// contract shared with the web UI stays index-based.
inline SettingInfo buildFontSizeSetting(const ReaderFontCatalog* registry
#ifdef XP_SD_FONT_CATALOG
                                        ,
                                        const XpSdChoices* choices
#endif
) {
  // Captured by copy: getSettingsList() returns by value and the lambdas outlive
  // this call, so they must not reference the registry.
  const std::vector<uint8_t> sizes =
#ifdef XP_SD_FONT_CATALOG
      readerFontPointSizes(*choices);
#else
      readerFontPointSizes(registry, SETTINGS.sdFontFamilyName);
#endif

  // Keep "pt" untranslated, as in the Rust Text Settings size labels.
  std::vector<std::string> labels;
  labels.reserve(sizes.size());
  std::transform(sizes.begin(), sizes.end(), std::back_inserter(labels),
                 [](uint8_t pt) { return std::to_string(pt) + " pt"; });

  SettingInfo s;
  s.nameId = StrId::STR_FONT_SIZE;
  s.type = SettingType::ENUM;
  s.enumStringValues = std::move(labels);
  s.key = "fontSize";
  s.category = StrId::STR_CAT_READER;
  s.inTextSettings = true;  // matches the static font-size entry it replaces

  s.valueGetter = [sizes]() -> uint8_t {
    const uint8_t pt = snapToNearestPointSize(sizes, SETTINGS.fontPointSize);
    const auto match = std::find(sizes.begin(), sizes.end(), pt);
    return match == sizes.end() ? 0 : static_cast<uint8_t>(match - sizes.begin());
  };

  s.valueSetter = [sizes](uint8_t v) {
    if (v < sizes.size()) SETTINGS.fontPointSize = sizes[v];
  };

  return s;
}

// Build the dictionary selection setting dynamically from the folders discovered
// under /dictionaries. "None" plus one option per dictionary; the selected folder
// name persists in SETTINGS.dictionaryName (saved/loaded manually in
// CrossPointSettings::toJson/fromJson — the generic loop skips dynamic entries).
inline constexpr char DICTIONARY_SETTING_KEY[] = "dictionaryName";
inline SettingInfo buildDictionarySetting(const std::vector<DictionaryEntry>& dictionaries, const char* none) {
  // Every listed folder name must fit the settings field whole: a name stored
  // cut short no longer names a folder, so its dictionary is never found.
  static_assert(sizeof(CrossPointSettings::dictionaryName) >= DictionaryRegistry::MAX_NAME_BYTES,
                "dictionaryName must hold any folder name DictionaryRegistry lists");
  std::vector<std::string> folderNames;
  folderNames.reserve(dictionaries.size());
  std::transform(dictionaries.begin(), dictionaries.end(), std::back_inserter(folderNames),
                 [](const DictionaryEntry& d) { return d.name; });

  SettingInfo s;
  s.nameId = StrId::STR_DICTIONARY;
  s.key = DICTIONARY_SETTING_KEY;  // web settings API; persisted by name, not by the generic loop
  s.type = SettingType::ENUM;
  s.enumStringValues.reserve(folderNames.size() + 1);
  s.enumStringValues.push_back(none);
  s.enumStringValues.insert(s.enumStringValues.end(), folderNames.begin(), folderNames.end());
  s.category = StrId::STR_CAT_READER;

  s.valueGetter = [folderNames]() -> uint8_t {
    const auto found = std::find(folderNames.begin(), folderNames.end(), SETTINGS.dictionaryName);
    return found == folderNames.end() ? 0 : static_cast<uint8_t>(found - folderNames.begin() + 1);
  };

  s.valueSetter = [folderNames](uint8_t v) {
    if (v == 0 || v > folderNames.size()) {
      SETTINGS.dictionaryName[0] = '\0';
      return;
    }
    strncpy(SETTINGS.dictionaryName, folderNames[v - 1].c_str(), sizeof(SETTINGS.dictionaryName) - 1);
    SETTINGS.dictionaryName[sizeof(SETTINGS.dictionaryName) - 1] = '\0';
  };

  return s;
}

inline std::vector<StrId> buildLongPressMenuValues() {
  std::vector<StrId> values = {StrId::STR_KOSYNC, StrId::STR_DISABLED, StrId::STR_BOOKMARK_OPTION,
                               StrId::STR_DICTIONARY};
  values.reserve(CrossPointSettings::LONG_PRESS_MENU_FUNCTION_COUNT);
  if (BoardConfig::hasHomeKey()) values.push_back(StrId::STR_READER_MENU);
  values.push_back(StrId::STR_SAVE_CLIPPING);
  values.push_back(StrId::STR_FOOTNOTES);
  return values;
}

inline uint8_t longPressMenuDisplayValue() {
  const uint8_t raw = SETTINGS.longPressMenuFunction;
  if (raw <= CrossPointSettings::LP_MENU_DICTIONARY) return raw;
  if (raw == CrossPointSettings::LP_MENU_READER_MENU) {
    return BoardConfig::hasHomeKey() ? CrossPointSettings::LP_MENU_READER_MENU : CrossPointSettings::LP_MENU_DISABLED;
  }
  if (raw < CrossPointSettings::LONG_PRESS_MENU_FUNCTION_COUNT) return BoardConfig::hasHomeKey() ? raw : raw - 1;
  return CrossPointSettings::LP_MENU_DISABLED;
}

inline uint8_t longPressMenuStoredValue(const uint8_t displayValue) {
  if (displayValue <= CrossPointSettings::LP_MENU_DICTIONARY) return displayValue;
  return BoardConfig::hasHomeKey() ? displayValue : displayValue + 1;
}

inline void setLongPressMenuFromDisplayValue(const uint8_t displayValue) {
  SETTINGS.longPressMenuFunction = longPressMenuStoredValue(displayValue);
}

inline SettingInfo buildLongPressMenuSetting() {
  return SettingInfo::DynamicEnum(StrId::STR_LONG_PRESS_MENU, buildLongPressMenuValues(), longPressMenuDisplayValue,
                                  setLongPressMenuFromDisplayValue, "longPressMenuFunction", StrId::STR_CAT_CONTROLS);
}

struct ShortPowerButtonOption {
  StrId label;
  uint8_t value;
};

// Menu order differs from the persisted enum order, so map by value.
inline std::vector<ShortPowerButtonOption> shortPowerButtonOptions() {
  std::vector<ShortPowerButtonOption> options = {{StrId::STR_IGNORE, CrossPointSettings::IGNORE},
                                                 {StrId::STR_SLEEP, CrossPointSettings::SLEEP},
                                                 {StrId::STR_PAGE_TURN, CrossPointSettings::PAGE_TURN},
                                                 {StrId::STR_FORCE_REFRESH, CrossPointSettings::FORCE_REFRESH},
                                                 {StrId::STR_FOOTNOTES, CrossPointSettings::FOOTNOTES}};
  options.reserve(CrossPointSettings::SHORT_PWRBTN_COUNT);
  if (BoardConfig::hasTouch()) {
    options.push_back({StrId::STR_CONFIRM, CrossPointSettings::PWR_CONFIRM});
  } else {
    options.push_back({StrId::STR_SAVE_CLIPPING, CrossPointSettings::CREATE_CLIPPING});
  }
  // Touch boards without a home key have no button for these shortcuts.
  if (BoardConfig::hasTouch() && (!BoardConfig::hasHomeKey() || BoardConfig::isEegoA4())) {
    options.push_back({StrId::STR_BOOKMARK_OPTION, CrossPointSettings::PWR_BOOKMARK});
    options.push_back({StrId::STR_KOSYNC, CrossPointSettings::PWR_SYNC});
    options.push_back({StrId::STR_READER_MENU, CrossPointSettings::PWR_READER_MENU});
  }
  return options;
}

inline std::vector<StrId> powerButtonLabels(const std::vector<ShortPowerButtonOption>& options) {
  std::vector<StrId> values;
  values.reserve(options.size());
  std::transform(options.begin(), options.end(), std::back_inserter(values),
                 [](const ShortPowerButtonOption& option) { return option.label; });
  return values;
}

inline uint8_t powerButtonDisplayValue(const std::vector<ShortPowerButtonOption>& options, uint8_t action) {
  const auto match = std::find_if(options.begin(), options.end(),
                                  [action](const ShortPowerButtonOption& option) { return option.value == action; });
  return match == options.end() ? CrossPointSettings::IGNORE : static_cast<uint8_t>(match - options.begin());
}

inline void setShortPowerButtonFromDisplayValue(const uint8_t displayValue) {
  const auto options = shortPowerButtonOptions();
  SETTINGS.shortPwrBtn = displayValue < options.size() ? options[displayValue].value : CrossPointSettings::IGNORE;
}

inline SettingInfo buildShortPowerButtonSetting() {
  return SettingInfo::DynamicEnum(
      StrId::STR_SHORT_PWR_BTN, powerButtonLabels(shortPowerButtonOptions()),
      [] { return powerButtonDisplayValue(shortPowerButtonOptions(), SETTINGS.shortPwrBtn); },
      setShortPowerButtonFromDisplayValue, "shortPwrBtn", StrId::STR_CAT_CONTROLS);
}

inline std::vector<ShortPowerButtonOption> doublePowerButtonOptions() {
  auto options = shortPowerButtonOptions();
  if (Frontlight.present()) options.push_back({StrId::STR_FRONTLIGHT, CrossPointSettings::PWR_FRONTLIGHT});
  return options;
}

inline SettingInfo buildDoublePowerButtonSetting() {
  return SettingInfo::DynamicEnum(
      StrId::STR_POWER_DOUBLE_CLICK, powerButtonLabels(doublePowerButtonOptions()),
      [] { return powerButtonDisplayValue(doublePowerButtonOptions(), SETTINGS.doublePwrBtn); },
      [](uint8_t value) {
        const auto options = doublePowerButtonOptions();
        SETTINGS.doublePwrBtn = value < options.size() ? options[value].value : CrossPointSettings::IGNORE;
      },
      "doublePwrBtn", StrId::STR_CAT_CONTROLS);
}

inline std::vector<StrId> homeThemeValues() {
  static constexpr StrId VALUES[] = {StrId::STR_THEME_CLASSIC, StrId::STR_THEME_LYRA, StrId::STR_THEME_LYRA_EXTENDED,
                                     StrId::STR_THEME_ROUNDEDRAFF, StrId::STR_THEME_COVER_GRID};
  const size_t count = UITheme::supportsCoverGrid() ? std::size(VALUES) : std::size(VALUES) - 1;
  return {VALUES, VALUES + count};
}

using SettingVisitor = void (*)(void* context, SettingInfo& info);

// Visits synchronously in list order. Borrowed references are valid only during
// the callback; move from the descriptor to retain ownership. Its board conditions
// must be fixed before settings load, or load and save would see different keys.
void forEachBaseSetting(SettingVisitor visit, void* context);
void forEachWebSetting(SettingVisitor visit, void* context);
// Same order without the web-only KOReader accessors, which have no settings field.
void forEachStoredSetting(SettingVisitor visit, void* context);

template <typename Fn>
void forEachBaseSetting(Fn& fn) {
  forEachBaseSetting([](void* context, SettingInfo& info) { (*static_cast<Fn*>(context))(info); }, &fn);
}

// Number of entries forEachBaseSetting() visits.
size_t countBaseSettings();

// True if this board hides the setting at runtime. UI-only: the probes have not
// run at load time, so the base list keeps these keys persisted.
inline bool isHiddenOnDevice(const SettingInfo& s) {
  switch (s.nameId) {
    // Frontlit and lightless variants of a board share one binary (EEGO A4);
    // presence is the I2C probe result from Frontlight.begin(). The slide
    // switch's position owns its bound function (the light at boot too).
    case StrId::STR_RESTORE_LIGHT_ON_WAKE:
      return !Frontlight.present() || slideSwitchOwnsLight();
    case StrId::STR_BRIGHTNESS:
    case StrId::STR_FRONTLIGHT:
      return !Frontlight.present();
    case StrId::STR_WARMTH:
      return !Frontlight.present() || !Frontlight.hasColorTemperature();
    case StrId::STR_NIGHT_MODE:
      return slideSwitchOwns(CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE);
    case StrId::STR_TOUCH_READER_CONTROLS:
      return slideSwitchOwns(CrossPointSettings::SLIDE_SWITCH_TOUCH_CONTROLS);
    // Tilt page turn needs an IMU with a gyroscope. A failed probe on one boot
    // must not drop the saved value.
    case StrId::STR_TILT_PAGE_TURN:
      return !halTiltSensor.isAvailable();
    // Clock settings need the RTC, as on the device (ClockSettingsActivity).
    case StrId::STR_CLOCK:
    case StrId::STR_CLOCK_FORMAT:
    case StrId::STR_TIMEZONE:
    case StrId::STR_CLOCK_DST:
    case StrId::STR_CLOCK_IN_HEADER:
    case StrId::STR_CLOCK_SYNCED:
      return !halClock.isAvailable();
    // Hidden on touch boards: the Home button actions (X4 Pro) or the short
    // power click (other touch boards) cover these shortcuts.
    case StrId::STR_LONG_PRESS_MENU:
      return BoardConfig::hasTouch();
    default:
      return false;
  }
}

// Visits the settings shown on this device in list order, one at a time, for
// callers that need not hold the whole list in memory. Entries whose key
// wants(key) rejects are skipped before their options are built; wants gets
// nullptr for entries without a key (actions). The visited entry is valid only
// during the callback; move from it to keep it.
template <bool native, typename Wants, typename Visit>
void forEachSetting(const char* noto, const char* none, const ReaderFontCatalog* registry,
                    const std::vector<DictionaryEntry>* dictionaries, Wants wants, Visit visit
#ifdef XP_SD_FONT_CATALOG
                    ,
                    const XpSdChoices* choices
#endif
) {
  bool dictionaryPending = dictionaries && !dictionaries->empty();
  const auto visitDictionary = [&] {
    dictionaryPending = false;
    if (!wants(DICTIONARY_SETTING_KEY)) return;
    SettingInfo s = buildDictionarySetting(*dictionaries, none);
    visit(s);
  };
  auto each = [&](SettingInfo& s) {
    if (isHiddenOnDevice(s)) return;
    if (s.valuePtr == &CrossPointSettings::vocabularyHistoryEnabled) {
      if (!dictionaryPending) return;
      visitDictionary();
    }
    if (dictionaryPending && s.category == StrId::STR_CAT_CONTROLS) visitDictionary();
    if (!wants(s.key)) return;
    if (s.nameId == StrId::STR_FONT_FAMILY && (
#ifdef XP_SD_FONT_CATALOG
                                                  choices->count > 0
#else
                                                  registry && registry->getFamilyCount() > 0
#endif
                                                  )) {
      s = buildFontFamilySetting(noto, registry
#ifdef XP_SD_FONT_CATALOG
                                 ,
                                 choices
#endif
      );
    } else if (s.nameId == StrId::STR_FONT_SIZE) {
      s = buildFontSizeSetting(registry
#ifdef XP_SD_FONT_CATALOG
                               ,
                               choices
#endif
      );
    }
    visit(s);
  };
  if constexpr (native)
    forEachBaseSetting(each);
  else
    forEachWebSetting([](void* p, SettingInfo& s) { (*static_cast<decltype(each)*>(p))(s); }, &each);
  if (dictionaryPending) visitDictionary();
}

// UI callers own the list for runtime filtering and font/dictionary options.
#ifdef XP_SD_FONT_CATALOG
inline std::vector<SettingInfo> getSettingsList(const ReaderFontCatalog* registry,
                                                const std::vector<DictionaryEntry>* dictionaries,
                                                const XpSdChoices* choices) {
#else
inline std::vector<SettingInfo> getSettingsList(const ReaderFontCatalog* registry = nullptr,
                                                const std::vector<DictionaryEntry>* dictionaries = nullptr) {
#endif
  std::vector<SettingInfo> v;
  // Room for every base entry and the dictionary, so the list never reallocates.
  v.reserve(countBaseSettings() + (dictionaries && !dictionaries->empty() ? 1 : 0));
  forEachSetting<true>(
      I18N.get(StrId::STR_NOTO_SANS), I18N.get(StrId::STR_NONE_OPT), registry, dictionaries,
      [](const char*) { return true; }, [&v](SettingInfo& s) { v.push_back(std::move(s)); }
#ifdef XP_SD_FONT_CATALOG
      ,
      choices
#endif
  );
  return v;
}
