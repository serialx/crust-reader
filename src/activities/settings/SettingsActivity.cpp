#include "SettingsActivity.h"

#include <BoardConfig.h>
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <Logging.h>
#include <Memory.h>
#include <WiFi.h>
#include <xp_app.h>
#include <xp_section.h>
#include <xp_ui_settings.h>

#include <algorithm>
#include <cstdio>
#include <cstring>

#include "ClearCacheActivity.h"
#include "CrossPointSettings.h"
#include "FontDownloadActivity.h"
#include "MappedInputManager.h"
#include "OtaUpdateActivity.h"
#include "SdCardFontSystem.h"
#include "SdFirmwareUpdateActivity.h"
#include "SettingsList.h"
#include "SilentRestart.h"
#include "activities/network/WifiSelectionActivity.h"
#include "activities/util/IntervalSelectionActivity.h"
#include "components/OptionPopup.h"
#include "components/UITheme.h"
#include "components/UIThemeTokens.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"
#include "util/PluginEvents.h"
#include "util/PluginLocations.h"

namespace {
static_assert(static_cast<uint8_t>(SettingAction::None) == XP_UI_SETTINGS_ACTION_NONE);
static_assert(static_cast<uint8_t>(SettingAction::RemapFrontButtons) == XP_UI_SETTINGS_ACTION_REMAP_FRONT_BUTTONS);
static_assert(static_cast<uint8_t>(SettingAction::CustomiseStatusBar) == XP_UI_SETTINGS_ACTION_CUSTOMISE_STATUS_BAR);
static_assert(static_cast<uint8_t>(SettingAction::ClockSettings) == XP_UI_SETTINGS_ACTION_CLOCK_SETTINGS);
static_assert(static_cast<uint8_t>(SettingAction::KOReaderSync) == XP_UI_SETTINGS_ACTION_KOREADER_SYNC);
static_assert(static_cast<uint8_t>(SettingAction::OPDSBrowser) == XP_UI_SETTINGS_ACTION_OPDS_BROWSER);
static_assert(static_cast<uint8_t>(SettingAction::Network) == XP_UI_SETTINGS_ACTION_NETWORK);
static_assert(static_cast<uint8_t>(SettingAction::Bluetooth) == XP_UI_SETTINGS_ACTION_BLUETOOTH);
static_assert(static_cast<uint8_t>(SettingAction::ClearCache) == XP_UI_SETTINGS_ACTION_CLEAR_CACHE);
static_assert(static_cast<uint8_t>(SettingAction::CheckForUpdates) == XP_UI_SETTINGS_ACTION_CHECK_FOR_UPDATES);
static_assert(static_cast<uint8_t>(SettingAction::SdFirmwareUpdate) == XP_UI_SETTINGS_ACTION_SD_FIRMWARE_UPDATE);
static_assert(static_cast<uint8_t>(SettingAction::Language) == XP_UI_SETTINGS_ACTION_LANGUAGE);
static_assert(static_cast<uint8_t>(SettingAction::DownloadFonts) == XP_UI_SETTINGS_ACTION_DOWNLOAD_FONTS);
static_assert(static_cast<uint8_t>(SettingAction::TextSettings) == XP_UI_SETTINGS_ACTION_TEXT_SETTINGS);
static_assert(static_cast<uint8_t>(SettingAction::Plugins) == XP_UI_SETTINGS_ACTION_PLUGINS);
static_assert(static_cast<uint8_t>(SettingAction::KeyboardLayouts) == XP_UI_SETTINGS_ACTION_KEYBOARD_LAYOUTS);
static_assert(static_cast<uint8_t>(SettingAction::HomeButton) == XP_UI_SETTINGS_ACTION_HOME_BUTTON);
static_assert(static_cast<uint8_t>(SettingAction::About) == XP_UI_SETTINGS_ACTION_ABOUT);
static_assert(static_cast<uint8_t>(SettingsSection::General) == XP_UI_SETTINGS_SECTION_GENERAL);
static_assert(static_cast<uint8_t>(SettingsSection::Display) == XP_UI_SETTINGS_SECTION_DISPLAY);
static_assert(static_cast<uint8_t>(SettingsSection::Reader) == XP_UI_SETTINGS_SECTION_READER);
static_assert(static_cast<uint8_t>(SettingsSection::Controls) == XP_UI_SETTINGS_SECTION_CONTROLS);
static_assert(static_cast<uint8_t>(SettingsSection::Library) == XP_UI_SETTINGS_SECTION_LIBRARY);
static_assert(static_cast<uint8_t>(SettingsSection::Network) == XP_UI_SETTINGS_SECTION_NETWORK);
static_assert(static_cast<uint8_t>(SettingsSection::End) == XP_UI_SETTINGS_SECTION_COUNT);
uint8_t categoryIdentity(const SettingInfo& setting) {
  if (setting.category == StrId::STR_CAT_SYSTEM) return 0;
  if (setting.category == StrId::STR_CAT_DISPLAY) return 1;
  if (setting.category == StrId::STR_CAT_READER) return 2;
  if (setting.category == StrId::STR_CAT_CONTROLS) return 3;
  return 4;
}
uint8_t fieldIdentity(const SettingInfo& setting) {
  const auto field = setting.valuePtr;
  if (field == &CrossPointSettings::libraryRecentOpenedOnly || field == &CrossPointSettings::libraryUseMetadata ||
      field == &CrossPointSettings::removeReadBooksFromRecents ||
      field == &CrossPointSettings::moveFinishedToReadFolder)
    return 1;
  if (field == &CrossPointSettings::sleepTimeoutMinutes) return 2;
  if (field == &CrossPointSettings::fadingFix) return 3;
  if (home_button::isSetting(field)) return 5;
  return 0;
}
uint8_t capabilities() {
  return (CrossPointSettings::fadingFixSupported() ? 0 : 1) | (halClock.isAvailable() ? 2 : 0) |
         (BoardConfig::isPicco() ? 4 : 0) | (BoardConfig::hasHomeKey() ? 8 : 0) |
         ((BoardConfig::hasTouch() || !BoardConfig::hasHorizontalKeys()) ? 16 : 0);
}
uint8_t controlIdentity(const SettingInfo& setting) {
  const auto field = setting.valuePtr;
  const auto* key = setting.key;
  if (key && (!strcmp(key, "shortPwrBtn") || !strcmp(key, "doublePwrBtn"))) return 1;
  if (field == &CrossPointSettings::frontButtonFollowOrientation ||
      field == &CrossPointSettings::backShortToFileBrowser)
    return 2;
  if (field == &CrossPointSettings::sideButtonLayout || field == &CrossPointSettings::sideButtonFollowOrientation)
    return 3;
  if (field == &CrossPointSettings::touchReaderControls || field == &CrossPointSettings::pageTurnGesture ||
      field == &CrossPointSettings::previousPageGesture || field == &CrossPointSettings::showReaderMenu)
    return 4;
  if (field == &CrossPointSettings::longPressButtonBehavior) return 5;
  if (key && !strcmp(key, "longPressMenuFunction")) return 6;
  return 0;
}

void facts(XpSectionFacts* out) {
  static constexpr StrId actionLabels[] = {StrId::STR_NONE_OPT,
                                           StrId::STR_REMAP_FRONT_BUTTONS,
                                           StrId::STR_CUSTOMISE_STATUS_BAR,
                                           StrId::STR_CLOCK,
                                           StrId::STR_KOREADER_SYNC,
                                           StrId::STR_OPDS_SERVERS,
                                           StrId::STR_WIFI_NETWORKS,
                                           StrId::STR_BT_PAGE_TURNER,
                                           StrId::STR_CLEAR_READING_CACHE,
                                           StrId::STR_CHECK_UPDATES,
                                           StrId::STR_SD_FIRMWARE_UPDATE,
                                           StrId::STR_LANGUAGE,
                                           StrId::STR_MANAGE_FONTS,
                                           StrId::STR_TEXT_SETTINGS,
                                           StrId::STR_PLUGINS,
                                           StrId::STR_KEYBOARD_LAYOUTS,
                                           StrId::STR_HOME_BUTTON,
                                           StrId::STR_ABOUT};
  static_assert(sizeof(SETTINGS.dictionaryName) == 128 && sizeof(SETTINGS.uiFontFamilyName) == 128);
  static_assert(CrossPointSettings::MIN_SLEEP_TIMEOUT_MINUTES == 1 &&
                CrossPointSettings::MAX_SLEEP_TIMEOUT_MINUTES == 31);
  static_assert(CrossPointSettings::SLEEP_SCREEN_MODE::QUICK_RESUME == 6);
  *out = {
      &SETTINGS.sleepScreen,
      &SETTINGS.quickResumeSleepScreen,
      &SETTINGS.sleepTimeoutMinutes,
      &SETTINGS.pluginsEnabled,
      &SETTINGS.pluginHubPromptHidden,
      &SETTINGS.libraryUseMetadata,
      SETTINGS.dictionaryName,
      SETTINGS.uiFontFamilyName,
      reinterpret_cast<const uint16_t*>(actionLabels),
      reinterpret_cast<const uint16_t*>(SETTINGS_SECTION_TITLES),
      {SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID},
      0,
      0,
      0,
      capabilities(),
      BoardConfig::hasTouch(),
      SETTINGS.shortPwrBtn == CrossPointSettings::SHORT_PWRBTN::FOOTNOTES,
      gpio.hasEdgeSideButtons(),
      {{&SETTINGS.frontButtonBack, &SETTINGS.frontButtonConfirm, &SETTINGS.frontButtonLeft, &SETTINGS.frontButtonRight},
       &SETTINGS.keyboardLayouts,
       MappedInputManager::frontButtonsInPhysicalOrder(),
       static_cast<uint8_t>(I18N.getLanguage()),
       GUI.homeThemeKind(),
       static_cast<int16_t>(UITheme::getInstance().getMetrics().contentSidePadding)}};
#if FREEINK_DEVICE_EEGO_A4
  if (BoardConfig::isEegoA4()) {
    out->calibration = static_cast<uint16_t>(StrId::STR_EEGO_A4_CALIBRATE_DISPLAY);
    out->prompt = static_cast<uint16_t>(StrId::STR_EEGO_A4_CALIBRATE_DISPLAY_PROMPT);
    out->measuring = static_cast<uint16_t>(StrId::STR_EEGO_A4_CALIBRATING_DISPLAY);
  }
#endif
}

// Like the save schema, collect only stable fields. Dynamic reader font rows
// belong to Text Settings. No UI translation or policy callbacks during this loan.
struct Schema {
  XpSectionDescriptor descriptors[96];
  XpSectionField fields[96];
  uint16_t labels[256];
  // Index zero means the stored byte is already the display index. These
  // three controls use device-specific option order in SettingsList.h.
  static constexpr size_t choices = CrossPointSettings::SHORT_PWRBTN_COUNT;
  static_assert(choices >= CrossPointSettings::LONG_PRESS_MENU_FUNCTION_COUNT && 3 * choices < 256);
  uint8_t codes[1 + 3 * choices];
  size_t count = 0, used = 0;
  bool failed = false;
  DictionaryRegistry::Context registry;
  std::vector<DictionaryEntry> dictionaries;

  void add(const SettingInfo& s) {
    const auto labelsForRow = s.enumLabels();
    if (count == std::size(fields) || labelsForRow.size() > std::size(labels) - used) {
      failed = true;
      return;
    }
    descriptors[count] = {categoryIdentity(s), fieldIdentity(s), s.inTextSettings, controlIdentity(s),
                          s.nameId == StrId::STR_UI_THEME};
    auto& field = fields[count++];
    field = {s.valuePtr ? &(SETTINGS.*s.valuePtr) : nullptr,
             labels + used,
             static_cast<uint16_t>(s.nameId),
             static_cast<uint8_t>(s.type),
             static_cast<uint8_t>(labelsForRow.size()),
             s.valueRange.min,
             s.valueRange.max,
             s.valueRange.step,
             0};
    if (s.nameId == StrId::STR_SHORT_PWR_BTN || s.nameId == StrId::STR_POWER_DOUBLE_CLICK) {
      const bool single = s.nameId == StrId::STR_SHORT_PWR_BTN;
      field.value = single ? &SETTINGS.shortPwrBtn : &SETTINGS.doublePwrBtn;
      field.codeOffset = single ? 1 : 1 + choices;
      const auto options = single ? shortPowerButtonOptions() : doublePowerButtonOptions();
      if (options.size() != field.count || field.count > choices) {
        failed = true;
        return;
      }
      for (size_t i = 0; i < field.count; ++i) codes[field.codeOffset + i] = options[i].value;
    } else if (s.nameId == StrId::STR_LONG_PRESS_MENU) {
      field.value = &SETTINGS.longPressMenuFunction;
      field.codeOffset = 1 + 2 * choices;
      if (field.count > choices) {
        failed = true;
        return;
      }
      for (uint8_t i = 0; i < field.count; ++i) codes[field.codeOffset + i] = longPressMenuStoredValue(i);
    }
    for (auto id : labelsForRow) labels[used++] = static_cast<uint16_t>(id);
  }
};

void* openSchema(XpDictionaryRegistry* io) {
  auto* schema = new (std::nothrow) Schema;
  if (schema && io) {
    schema->dictionaries.reserve(8);
    schema->registry.output = &schema->dictionaries;
    *io = DictionaryRegistry::services(schema->registry);
  }
  return schema;
}
bool collectSchema(void* storage, XpSectionSchema* out) {
  auto& schema = *static_cast<Schema*>(storage);
  auto& dictionaries = schema.dictionaries;
  DictionaryRegistry::sortByName(dictionaries);
  forEachStoredSetting(
      [](void* p, SettingInfo& s) {
        if (isHiddenOnDevice(s)) return;
        auto& bank = *static_cast<Schema*>(p);
        if (s.valuePtr == &CrossPointSettings::vocabularyHistoryEnabled) {
          if (bank.dictionaries.empty()) return;
          bank.add(
              SettingInfo::Enum(StrId::STR_DICTIONARY, nullptr, {}, DICTIONARY_SETTING_KEY, StrId::STR_CAT_READER));
        }
        bank.add(s);
      },
      storage);
  *out = {schema.descriptors, schema.fields, schema.count, dictionaries.size(), schema.codes};
  return !schema.failed;
}
}  // namespace

void xp_settings_menu_fields(XpMenuFields* out) {
  static_assert(static_cast<unsigned>(HomeButtonAction::Count) == 13);
  *out = {{&SETTINGS.homeButtonTapAction, &SETTINGS.homeButtonDoubleTapAction, &SETTINGS.homeButtonLongPressAction},
          {&SETTINGS.statusBarChapterPageCount, &SETTINGS.statusBarBookProgressPercentage,
           &SETTINGS.statusBarProgressBar, &SETTINGS.statusBarProgressBarThickness, &SETTINGS.statusBarTitle,
           &SETTINGS.statusBarBattery, &SETTINGS.xtcStatusBarMode, &SETTINGS.statusBarClock},
          &SETTINGS.language,
          SORTED_LANGUAGE_INDICES,
          static_cast<uint8_t>(std::size(SORTED_LANGUAGE_INDICES)),
          static_cast<uint8_t>(I18N.getLanguage())};
}

void xp_settings_apply_language(uint8_t value) { I18N.applySelectedLanguage(static_cast<Language>(value)); }

const XpSectionPhysical XP_SECTION_PHYSICAL{
    facts,
    openSchema,
    collectSchema,
    [](const void* storage, size_t i) { return static_cast<const Schema*>(storage)->dictionaries[i].name.c_str(); },
    [](void* storage) { delete static_cast<Schema*>(storage); },
    [](char* out, const char* format, unsigned value) { snprintf(out, 32, format, value); },
    [] { return sdFontSystem.activeUiFontName(); },
    [](const char* name, bool ok, bool vector) { sdFontSystem.uiFontBound(name, ok, vector); },
    [] {
      if (WiFi.getMode() == WIFI_MODE_NULL) return false;
      WiFi.disconnect(false);
      return true;
    },
    prepareSilentRestartToSettings,
    finishSilentRestart,
    [] {
#if FREEINK_DEVICE_EEGO_A4
      const auto median = display.calibrateVcom();
      if (median)
        LOG_INF("SET", "Display calibration saved: VCOM 0x%02X", static_cast<unsigned>(median));
      else
        LOG_ERR("SET", "Display calibration failed; previous setting kept. On early failure, check panel response.");
      return median != 0;
#else
      return false;
#endif
    },
    [](void* popup, unsigned i) { return static_cast<OptionPopup*>(popup)->optionLabel(i); },
    [] {
#if FREEINK_DEVICE_EEGO_A4
      extern GfxRenderer renderer;
      renderer.clearScreen();
#endif
    },
    PluginLocations::beginScan,
    PluginLocations::finishScan,
    PluginLocations::samplePlugin,
    PluginLocations::keepPlugin,
    pluginevents::prepareSubscriptions,
    pluginevents::releaseSubscriptions};

std::unique_ptr<Activity> createSettingsChild(GfxRenderer& renderer, MappedInputManager& input, SettingAction action) {
  switch (action) {
    case SettingAction::ClearCache:
      return makeUniqueNoThrow<ClearCacheActivity>(renderer, input);
    case SettingAction::CheckForUpdates:
      return makeUniqueNoThrow<OtaUpdateActivity>(renderer, input);
    case SettingAction::SdFirmwareUpdate:
      return makeUniqueNoThrow<SdFirmwareUpdateActivity>(renderer, input);
    case SettingAction::DownloadFonts:
      return makeUniqueNoThrow<FontDownloadActivity>(renderer, input);
    case SettingAction::Network: {
      auto child = makeUniqueNoThrow<WifiSelectionActivity>(renderer, input, false);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (child) child->setRestartHandoff();
#endif
      return child;
    }
    default:
      return nullptr;
  }
}
