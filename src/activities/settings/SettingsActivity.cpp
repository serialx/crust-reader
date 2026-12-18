#include "SettingsActivity.h"

#include <BlePageTurner.h>
#include <BoardConfig.h>
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalDisplay.h>
#include <Logging.h>
#include <Memory.h>
#include <WiFi.h>
#include <xp_app.h>

#include <algorithm>
#include <cstdio>
#include <cstring>

#include "AboutActivity.h"
#include "BleSettingsActivity.h"
#include "ButtonRemapActivity.h"
#include "ClearCacheActivity.h"
#include "ClockSettingsActivity.h"
#include "CrossPointSettings.h"
#include "FontDownloadActivity.h"
#include "HomeButtonSettingsActivity.h"
#include "KeyboardLayoutsActivity.h"
#include "LanguageSelectActivity.h"
#include "MappedInputManager.h"
#include "OpdsServerListActivity.h"
#include "OtaUpdateActivity.h"
#include "SdCardFontSystem.h"
#include "SdFirmwareUpdateActivity.h"
#include "SettingsList.h"
#include "SilentRestart.h"
#include "StatusBarSettingsActivity.h"
#include "activities/network/WifiSelectionActivity.h"
#include "activities/util/IntervalSelectionActivity.h"
#include "components/UITheme.h"
#include "components/UIThemeTokens.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"
#include "util/PluginEvents.h"

namespace fui = freeink::ui;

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
         ((BoardConfig::hasTouch() || !BoardConfig::hasHorizontalKeys()) ? 16 : 0) |
         (bleturner::status().compiledIn ? 32 : 0);
}
SettingsSection sectionFor(const SettingInfo& setting) {
  return static_cast<SettingsSection>(xp_ui_settings_section(categoryIdentity(setting), fieldIdentity(setting)));
}
bool showOnDevice(const SettingInfo& setting) {
  return xp_ui_settings_visible(categoryIdentity(setting), fieldIdentity(setting), setting.inTextSettings,
                                capabilities(),
                                SETTINGS.shortPwrBtn == CrossPointSettings::SHORT_PWRBTN::FOOTNOTES) != 0;
}

// The shared long-press setting deliberately appears in both button groups.
bool belongsToControlsGroup(const SettingInfo& setting, ControlsGroup group) {
  const auto field = setting.valuePtr;
  const bool power =
      setting.key && (std::strcmp(setting.key, "shortPwrBtn") == 0 || std::strcmp(setting.key, "doublePwrBtn") == 0);
  const bool menu = setting.key && std::strcmp(setting.key, "longPressMenuFunction") == 0;
  const bool shared = field == &CrossPointSettings::longPressButtonBehavior;
  switch (group) {
    case ControlsGroup::Power:
      return power;
    case ControlsGroup::Front:
      return shared || menu || field == &CrossPointSettings::frontButtonFollowOrientation ||
             field == &CrossPointSettings::backShortToFileBrowser;
    case ControlsGroup::Side:
      return shared || field == &CrossPointSettings::sideButtonLayout ||
             field == &CrossPointSettings::sideButtonFollowOrientation;
    case ControlsGroup::Touch:
      return field == &CrossPointSettings::touchReaderControls || field == &CrossPointSettings::pageTurnGesture ||
             field == &CrossPointSettings::previousPageGesture || field == &CrossPointSettings::showReaderMenu;
    case ControlsGroup::Root:
      return !belongsToControlsGroup(setting, ControlsGroup::Power) &&
             !belongsToControlsGroup(setting, ControlsGroup::Front) &&
             !belongsToControlsGroup(setting, ControlsGroup::Side) &&
             !belongsToControlsGroup(setting, ControlsGroup::Touch);
  }
  return false;
}

// Index zero is the translated None row. Rust stores the actual folder
// from the live list or the popup's own copy, before the section saves.
void pickDictionary(uint8_t index, const char* label) {
  const XpUiSettingsWrite write{reinterpret_cast<uint8_t*>(SETTINGS.dictionaryName), sizeof(SETTINGS.dictionaryName),
                                label};
  xp_ui_settings_menu_edit(XP_UI_SETTINGS_PICK_DICTIONARY, index, 0, &write);
}

// Device-only action rows added per section, beyond the shared list.
constexpr size_t EXTRA_ROWS_PER_SECTION = 6;
}  // namespace

void SettingsActivity::rebuildSettings() {
  // Pick up any fonts uploaded/deleted over the web server since the last
  // reader activity ran — otherwise the font-family picker shows stale list.
  sdFontSystem.refreshIfDirty();

  // Rescan /dictionaries on every rebuild to pick up dictionaries copied to the
  // SD card since the last visit. Only the Reader section shows the row.
  std::vector<DictionaryEntry> dictionaries;
  if (section == SettingsSection::Reader) DictionaryRegistry::discover(dictionaries);

  auto all = getSettingsList(&sdFontSystem.registry(), &dictionaries);

  const auto include = [this](const SettingInfo& setting) {
    return sectionFor(setting) == section && showOnDevice(setting) &&
           (section != SettingsSection::Controls || belongsToControlsGroup(setting, controlsGroup));
  };
  const size_t count = std::count_if(all.begin(), all.end(), include);
  RenderLock paint(RenderLock::Mode::Try);
  SettingsRowsLock rows(rowsState, SettingsRowsLock::Owner::Input);
  settings.clear();
  settings.reserve(count + EXTRA_ROWS_PER_SECTION);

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
  const auto addAction = [this](SettingsSection target, StrId name, SettingAction action) {
    if (target == section) settings.push_back(SettingInfo::Action(name, action));
  };
  const uint8_t caps = capabilities();
  for (uint8_t i = 0;; ++i) {
    const auto action = xp_ui_settings_extra(static_cast<uint8_t>(section), caps, i);
    if (action == XP_UI_SETTINGS_ACTION_NONE) break;
    if (action == XP_UI_SETTINGS_SHARED_ROWS) {
      if (section == SettingsSection::Controls) {
        // Remapping assigns four roles to four distinct physical front keys.
        const bool canRemapFront = !(caps & 16);
        if (controlsGroup == ControlsGroup::Root) {
          const auto addGroup = [&](ControlsGroup group, StrId title, SettingAction action) {
            if (std::any_of(all.begin(), all.end(),
                            [&](const SettingInfo& setting) {
                              return sectionFor(setting) == section && showOnDevice(setting) &&
                                     belongsToControlsGroup(setting, group);
                            }) ||
                (group == ControlsGroup::Front && canRemapFront)) {
              addAction(section, title, action);
            }
          };
          addGroup(ControlsGroup::Power, StrId::STR_POWER_BUTTON, SettingAction::ControlsPower);
          if (!BoardConfig::hasTouch()) {
            addGroup(ControlsGroup::Front, StrId::STR_FRONT_BUTTONS, SettingAction::ControlsFront);
          }
          addGroup(ControlsGroup::Side, StrId::STR_SIDE_BUTTONS, SettingAction::ControlsSide);
          addGroup(ControlsGroup::Touch, StrId::STR_TAPS_AND_GESTURES, SettingAction::ControlsTouch);
        } else if (controlsGroup == ControlsGroup::Front && canRemapFront) {
          addAction(section, StrId::STR_REMAP_FRONT_BUTTONS, SettingAction::RemapFrontButtons);
        }
      }

      for (auto& setting : all) {
        if (!include(setting)) continue;
        if (section == SettingsSection::Controls && setting.valuePtr == &CrossPointSettings::longPressButtonBehavior) {
          setting.nameId = StrId::STR_PAGE_TURN_LONG_PRESS;
        }
        const bool isUiTheme = setting.nameId == StrId::STR_UI_THEME;
        settings.push_back(std::move(setting));
        if (isUiTheme) addAction(SettingsSection::Display, StrId::STR_UI_FONT, SettingAction::UiFont);
      }

      if (section == SettingsSection::Controls && controlsGroup == ControlsGroup::Front) {
        for (const char* key : {"longPressButtonBehavior", "longPressMenuFunction"}) {
          const auto row = std::find_if(settings.begin(), settings.end(), [key](const SettingInfo& setting) {
            return setting.key && std::strcmp(setting.key, key) == 0;
          });
          if (row != settings.end()) std::rotate(row, row + 1, settings.end());
        }
      }

    } else {
      if (action == XP_UI_SETTINGS_ACTION_HOME_BUTTON && controlsGroup != ControlsGroup::Root) continue;
      settings.push_back(SettingInfo::Action(actionLabels[action], static_cast<SettingAction>(action)));
    }
  }
#if FREEINK_DEVICE_EEGO_A4
  if (BoardConfig::isEegoA4()) {
    addAction(SettingsSection::Display, StrId::STR_EEGO_A4_CALIBRATE_DISPLAY, SettingAction::CalibrateDisplay);
  }
#endif
  addAction(SettingsSection::Library, StrId::STR_LIBRARY_REBUILD, SettingAction::RefreshLibrary);
  // A paint can still borrow the old strings after its scene has been built.
  rowsNeedRebuild = !paint.ownsLock() && entryReady.load(std::memory_order_relaxed);
  if (!rowsNeedRebuild) rebuildRowItems();
}

SettingsActivity::SettingsActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                   const SettingsSection section, const ControlsGroup controlsGroup)
    : SettingsUiActivity("Settings", renderer, mappedInput, XP_UI_SETTINGS_SECTION),
      section(section),
      controlsGroup(controlsGroup) {}

void SettingsActivity::onEnter() {
  if (!initializeUi()) return;

  quickResume.preserve =
      SETTINGS.quickResumeSleepScreen == CrossPointSettings::QUICK_RESUME_SLEEP_SCREEN::QUICK_RESUME_AFTER_TIMEOUT;
  quickResume.automatic = false;
  syncQuickResumeTimeoutForSleepScreen(/*sleepScreenChanged=*/true, /*quickResumeTimeoutChanged=*/false);

  rebuildSettings();
  entryReady.store(true, std::memory_order_release);
  requestUpdate();
}

// Rebuilds rowValues_/rowItems_ (label + actionValue) for settings.
// Structural — call only when the setting list changes, never from
// prepareRows(), which only refreshes rowValues_ content and rowItems_[].value
// pointers in place.
void SettingsActivity::rebuildRowItems() {
  rowValues_.assign(settings.size(), std::string());
  rowItems_.clear();
  rowItems_.reserve(settings.size());
  for (size_t i = 0; i < settings.size(); i++) {
    SettingsUiRow item;
    item.label = I18N.get(settings[i].nameId);
    item.actionValue = static_cast<int16_t>(i);
    item.opensPicker = settings[i].type == SettingType::ACTION || settings[i].nameId == StrId::STR_TIME_TO_SLEEP;
    rowItems_.push_back(item);
  }
}

const char* SettingsActivity::headerTitle() const {
  switch (controlsGroup) {
    case ControlsGroup::Power:
      return tr(STR_POWER_BUTTON);
    case ControlsGroup::Front:
      return tr(STR_FRONT_BUTTONS);
    case ControlsGroup::Side:
      return tr(STR_SIDE_BUTTONS);
    case ControlsGroup::Touch:
      return tr(STR_TAPS_AND_GESTURES);
    case ControlsGroup::Root:
      break;
  }
  return I18N.get(SETTINGS_SECTION_TITLES[static_cast<size_t>(section)]);
}

void SettingsActivity::activateIndex(const int index) {
  if (optionPopup.isActive()) return;
  // Most rows repaint a different surface (popup, sub-activity, new value);
  // a lingering tap flash would gray an unrelated element.

  selectIndex(index);
  toggleSelectedSetting();
  requestUpdate();
}

void SettingsActivity::applyUiSettingChange(uint8_t CrossPointSettings::* valuePtr) {
  if (valuePtr != &CrossPointSettings::uiTheme) return;
  UITheme::getInstance().changeTheme(static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme));
  resetUi();
}

bool SettingsActivity::handleCustomInput() {
  return optionPopup.handleInput(mappedInput, [this] { requestUpdate(); });
}

void SettingsActivity::toggleSelectedSetting() {
  mappedInput.resetHomeButtonInput();
  const int selectedSetting = selectedIndex();
  if (selectedSetting < 0 || selectedSetting >= static_cast<int>(settings.size())) {
    return;
  }

  const auto& setting = settings[selectedSetting];
  const bool sleepScreenChanged = setting.valuePtr == &CrossPointSettings::sleepScreen;
  const bool quickResumeTimeoutChanged = setting.valuePtr == &CrossPointSettings::quickResumeSleepScreen;

  if (setting.nameId == StrId::STR_TIME_TO_SLEEP) {
    openSleepTimeoutPicker();
    return;
  }

  if (setting.type == SettingType::TOGGLE && setting.valuePtr != nullptr) {
    // Toggle the boolean value using the member pointer
    const bool currentValue = SETTINGS.*(setting.valuePtr);
    SETTINGS.*(setting.valuePtr) = xp_ui_settings_edit(0, currentValue, 0, 0, 0, 0).value;
  } else if (setting.type == SettingType::ENUM && setting.valuePtr != nullptr) {
    const uint8_t currentValue = SETTINGS.*(setting.valuePtr);
    const auto enumLabels = setting.enumLabels();
    const auto edit = xp_ui_settings_edit(1, currentValue, static_cast<uint8_t>(enumLabels.size()), 0, 0, 0);
    if (edit.kind == XP_UI_SETTINGS_POPUP) {
      const auto valuePtr = setting.valuePtr;
      optionPopup.show(setting.nameId, enumLabels.data(), static_cast<int>(enumLabels.size()), currentValue,
                       [this, valuePtr, sleepScreenChanged, quickResumeTimeoutChanged](int idx) {
                         SETTINGS.*valuePtr = idx;
                         syncQuickResumeTimeoutForSleepScreen(sleepScreenChanged, quickResumeTimeoutChanged);
                         SETTINGS.saveToFile();
                         rebuildSettings();
                         applyUiSettingChange(valuePtr);
                       });
      requestUpdate();
      return;
    }
    if (edit.kind != XP_UI_SETTINGS_SAVE_VALUE) return;
    SETTINGS.*(setting.valuePtr) = edit.value;
  } else if (setting.type == SettingType::ENUM && setting.valueGetter && setting.valueSetter) {
    const uint8_t totalValues = setting.enumStringValues.empty()
                                    ? static_cast<uint8_t>(setting.enumLabels().size())
                                    : static_cast<uint8_t>(setting.enumStringValues.size());
    const uint8_t cur = setting.valueGetter();
    const auto edit = xp_ui_settings_edit(1, cur, totalValues, 0, 0, 0);
    const bool dictionary = setting.nameId == StrId::STR_DICTIONARY;
    if (edit.kind == XP_UI_SETTINGS_POPUP) {
      const auto valueSetter = dictionary ? nullptr : setting.valueSetter;
      auto onSelect = [this, valueSetter, sleepScreenChanged, quickResumeTimeoutChanged](int idx) {
        if (valueSetter)
          valueSetter(idx);
        else
          pickDictionary(idx, optionPopup.optionLabel(static_cast<uint8_t>(idx)));
        syncQuickResumeTimeoutForSleepScreen(sleepScreenChanged, quickResumeTimeoutChanged);
        SETTINGS.saveToFile();
        rebuildSettings();
      };
      if (!setting.enumStringValues.empty()) {
        optionPopup.show(setting.nameId, setting.enumStringValues, cur, std::move(onSelect));
      } else {
        const auto enumLabels = setting.enumLabels();
        optionPopup.show(setting.nameId, enumLabels.data(), static_cast<int>(enumLabels.size()), cur,
                         std::move(onSelect));
      }
      requestUpdate();
      return;
    }
    if (edit.kind != XP_UI_SETTINGS_SAVE_VALUE) return;
    if (dictionary)
      pickDictionary(edit.value, setting.enumStringValues[edit.value].c_str());
    else
      setting.valueSetter(edit.value);
  } else if (setting.type == SettingType::VALUE && setting.valuePtr != nullptr) {
    SETTINGS.*setting.valuePtr = xp_ui_settings_edit(3, SETTINGS.*setting.valuePtr, 0, setting.valueRange.min,
                                                     setting.valueRange.max, setting.valueRange.step)
                                     .value;
  } else if (setting.type == SettingType::ACTION) {
    auto resultHandler = [this](const ActivityResult&) { SETTINGS.saveToFile(); };

    const auto menuReturned = [this, action = setting.action](const ActivityResult&) {
      const auto result = xp_ui_settings_menu_edit(XP_UI_SETTINGS_CHILD_RETURN, static_cast<int>(action), 0, nullptr);
      if (result.invalidate) rebuildSettings();
    };
    switch (setting.action) {
      case SettingAction::ControlsPower:
      case SettingAction::ControlsFront:
      case SettingAction::ControlsSide:
      case SettingAction::ControlsTouch: {
        ControlsGroup group = ControlsGroup::Root;
        switch (setting.action) {
          case SettingAction::ControlsPower:
            group = ControlsGroup::Power;
            break;
          case SettingAction::ControlsFront:
            group = ControlsGroup::Front;
            break;
          case SettingAction::ControlsSide:
            group = ControlsGroup::Side;
            break;
          case SettingAction::ControlsTouch:
            group = ControlsGroup::Touch;
            break;
          default:
            break;  // Only the four group actions reach this branch.
        }
        // The activity stack owns the child until Back returns to this menu.
        auto activity = makeUniqueNoThrow<SettingsActivity>(renderer, mappedInput, SettingsSection::Controls, group);
        if (!activity) {
          LOG_ERR("SET", "OOM: Controls settings (%u bytes)", static_cast<unsigned>(sizeof(SettingsActivity)));
          return;
        }
        startActivityForResult(std::move(activity), [this](const ActivityResult&) { requestUpdate(); });
        return;
      }
      case SettingAction::HomeButton: {
        // Activities must outlive this call and are owned by the activity stack.
        auto activity = makeUniqueNoThrow<HomeButtonSettingsActivity>(renderer, mappedInput);
        if (!activity) {
          LOG_ERR("SET", "OOM: Home button settings");
          return;
        }
        startActivityForResult(std::move(activity), [this](const ActivityResult&) { requestUpdate(); });
        return;
      }
      case SettingAction::RemapFrontButtons:
        startActivityForResult(std::make_unique<ButtonRemapActivity>(renderer, mappedInput), resultHandler);
        break;
      case SettingAction::CustomiseStatusBar:
        startActivityForResult(std::make_unique<StatusBarSettingsActivity>(renderer, mappedInput), menuReturned);
        break;
      case SettingAction::ClockSettings:
        if (auto activity = makeUniqueNoThrow<ClockSettingsActivity>(renderer, mappedInput)) {
          startActivityForResult(std::move(activity), menuReturned);
        } else {
          LOG_ERR("SETTINGS", "OOM: ClockSettingsActivity");
        }
        break;
      case SettingAction::KOReaderSync: {
        const XpAppEvent event{.kind = XP_APP_PUSH_KOREADER_SETTINGS};
        if (xp_app_event(&event) == XP_APP_ACCEPTED) this->resultHandler = resultHandler;
        break;
      }
      case SettingAction::OPDSBrowser:
        startActivityForResult(std::make_unique<OpdsServerListActivity>(renderer, mappedInput), resultHandler);
        break;
      case SettingAction::Network: {
        auto activity = makeUniqueNoThrow<WifiSelectionActivity>(renderer, mappedInput, false);
        if (!activity) {
          LOG_ERR("SETTINGS", "OOM: WifiSelectionActivity");
          return;
        }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
        activity->setRestartHandoff();
#endif
        startActivityForResult(std::move(activity), [](const ActivityResult&) {
          SETTINGS.saveToFile();
          // Every other WiFi consumer hands the radio to a session it owns;
          // these rows only save credentials, so nothing here would ever
          // release the driver's heap. The scan alone brings it up, so tear
          // down whether or not the user joined a network.
          if (WiFi.getMode() == WIFI_MODE_NULL) return;
          WiFi.disconnect(false);
          delay(30);
          // Unlike the onExit() teardowns, this runs from the loop task with
          // no lock held; the restart popup paints straight to the panel.
          RenderLock lock;
          silentRestartToSettings();
        });
        break;
      }
      case SettingAction::Bluetooth: {
        auto activity = makeUniqueNoThrow<BleSettingsActivity>(renderer, mappedInput);
        if (!activity) {
          LOG_ERR("SETTINGS", "OOM: BleSettingsActivity");
          return;
        }
        startActivityForResult(std::move(activity), resultHandler);
        break;
      }
      case SettingAction::ClearCache:
        startActivityForResult(std::make_unique<ClearCacheActivity>(renderer, mappedInput), resultHandler);
        break;
      case SettingAction::RefreshLibrary: {
        // Blocking, like the Library screen's own rebuild: the walk needs the
        // card to itself, so the render task stays locked out.
        RenderLock lock;
        GUI.drawPopup(renderer, tr(STR_LIBRARY_REBUILDING));
        const auto result =
            xp_ui_settings_menu_edit(XP_UI_SETTINGS_REBUILD_LIBRARY, 0, SETTINGS.libraryUseMetadata, nullptr);
        if (result.kind != XP_UI_SETTINGS_COMMIT) LOG_ERR("SET", "library index build failed");
        GUI.drawPopup(renderer, I18N.get(static_cast<StrId>(result.value)));
        delay(1000);
        requestUpdate();
        break;
      }
      case SettingAction::CheckForUpdates:
        startActivityForResult(std::make_unique<OtaUpdateActivity>(renderer, mappedInput), resultHandler);
        break;
      case SettingAction::SdFirmwareUpdate:
        startActivityForResult(std::make_unique<SdFirmwareUpdateActivity>(renderer, mappedInput), resultHandler);
        break;
      case SettingAction::DownloadFonts:
        startActivityForResult(std::make_unique<FontDownloadActivity>(renderer, mappedInput),
                               [this](const ActivityResult&) {
                                 SETTINGS.saveToFile();
                                 rebuildSettings();
                               });
        break;
      case SettingAction::TextSettings:
        if (activityManager.pushTextSettings()) {
          // Text edits are saved as they happen.
          this->resultHandler = [this](const ActivityResult&) { rebuildSettings(); };
        }
        break;
      case SettingAction::Language:
        startActivityForResult(std::make_unique<LanguageSelectActivity>(renderer, mappedInput), menuReturned);
        break;
      case SettingAction::Plugins: {
        static constexpr StrId OPTIONS[] = {StrId::STR_ENABLED, StrId::STR_DISABLED, StrId::STR_CANCEL};
        optionPopup.show(StrId::STR_PLUGINS, OPTIONS, 3, SETTINGS.pluginsEnabled ? 0 : 1, [this](const int idx) {
          if (idx == 2) return;
          SETTINGS.pluginsEnabled = idx == 0 ? 1 : 0;
          // Turning plugins on brings back a dismissed Plugin Hub install row.
          if (SETTINGS.pluginsEnabled) SETTINGS.pluginHubPromptHidden = 0;
          SETTINGS.saveToFile();
          // Applies to event delivery now, not after a reboot.
          pluginevents::refreshSubscriptions();
          rebuildSettings();
        });
        requestUpdate();
        return;
      }
      case SettingAction::KeyboardLayouts:
        if (auto activity = makeUniqueNoThrow<KeyboardLayoutsActivity>(renderer, mappedInput)) {
          startActivityForResult(std::move(activity), nullptr);
        } else {
          LOG_ERR("SETTINGS", "OOM: KeyboardLayoutsActivity");
        }
        break;
#if FREEINK_DEVICE_EEGO_A4
      case SettingAction::CalibrateDisplay: {
        const char* const options[] = {tr(STR_CANCEL), tr(STR_CONFIRM)};
        optionPopup.showMessage(
            tr(STR_EEGO_A4_CALIBRATE_DISPLAY), tr(STR_EEGO_A4_CALIBRATE_DISPLAY_PROMPT), options, 2, 0,
            [this](int selection) {
              if (selection != 1) return;
              // Keep other renders off the panel until the measurement finishes.
              RenderLock lock;
              renderer.clearScreen();
              GUI.drawPopup(renderer, tr(STR_EEGO_A4_CALIBRATING_DISPLAY));
              const auto median = display.calibrateVcom();
              if (median) {
                LOG_INF("SET", "Display calibration saved: VCOM 0x%02X", static_cast<unsigned>(median));
              } else {
                LOG_ERR("SET",
                        "Display calibration failed; previous setting kept. On early failure, check panel response.");
              }
              const char* const done[] = {tr(STR_OK_BUTTON)};
              optionPopup.showMessage(tr(STR_EEGO_A4_CALIBRATE_DISPLAY),
                                      median ? tr(STR_DONE) : tr(STR_ERROR_GENERAL_FAILURE), done, 1, 0, nullptr);
              redrawPopupBackground = true;
            });
        break;
      }
#endif
      case SettingAction::UiFont:
        openUiFontPicker();
        return;
      case SettingAction::About:
        if (auto activity = makeUniqueNoThrow<AboutActivity>(renderer, mappedInput)) {
          startActivityForResult(std::move(activity), nullptr);
        } else {
          LOG_ERR("SETTINGS", "OOM: AboutActivity");
        }
        break;
      case SettingAction::None:
        // Do nothing
        break;
    }
    return;  // Results will be handled in the result handler, so we can return early here
  } else {
    return;
  }

  syncQuickResumeTimeoutForSleepScreen(sleepScreenChanged, quickResumeTimeoutChanged);
  SETTINGS.saveToFile();
  const auto valuePtr = setting.valuePtr;  // rebuildSettings() replaces `setting`
  rebuildSettings();
  applyUiSettingChange(valuePtr);
  // Rows can appear/disappear with a change (e.g. the footnote-back toggle).
  selectIndex(std::min(selectedSetting, static_cast<int>(settings.size()) - 1));
}

void SettingsActivity::syncQuickResumeTimeoutForSleepScreen(bool screenChanged, bool timeoutChanged) {
  SETTINGS.quickResumeSleepScreen = xp_ui_settings_quick_resume(
      &quickResume, SETTINGS.quickResumeSleepScreen,
      SETTINGS.sleepScreen == CrossPointSettings::SLEEP_SCREEN_MODE::QUICK_RESUME, screenChanged, timeoutChanged);
}

void SettingsActivity::openUiFontPicker() {
  const auto& catalog = sdFontSystem.registry();
  const size_t count = catalog.getFamilyCount();
  std::vector<std::string> options;
  options.reserve(count + 1);
  options.emplace_back(tr(STR_DEFAULT_VALUE));
  int current = 0;
  for (size_t i = 0; i < count; ++i) {
    const auto family = catalog.family(i);
    if (!family || !SdCardFontSystem::supportsUiFont(*family)) continue;
    options.emplace_back(family->name, family->length);
    if (options.back() == SETTINGS.uiFontFamilyName) current = static_cast<int>(options.size()) - 1;
  }
  optionPopup.show(StrId::STR_UI_FONT, std::move(options), current, [this](int idx) {
    const char* name = idx == 0 ? "" : optionPopup.optionLabel(idx);
    bool applied;
    {
      RenderLock lock;
      if (strcmp(name, sdFontSystem.activeUiFontName()) == 0 && strcmp(name, SETTINGS.uiFontFamilyName) == 0) return;
      char previous[sizeof(SETTINGS.uiFontFamilyName)];
      snprintf(previous, sizeof(previous), "%s", sdFontSystem.activeUiFontName());
      applied = sdFontSystem.applyUiFont(renderer, name);
      if (!applied && previous[0] != '\0') sdFontSystem.applyUiFont(renderer, previous);
      resetUi();
      if (!applied) {
        const char* const errorOptions[] = {tr(STR_OK_BUTTON)};
        optionPopup.showMessage("", tr(STR_UI_FONT_LOAD_FAILED), errorOptions, 1, 0, nullptr);
#if !FREEINK_UC8253_RESIDENT_ONLY
        redrawPopupBackground = true;
#endif
      }
    }
    if (!applied) return;
    if (strcmp(name, SETTINGS.uiFontFamilyName) != 0) {
      snprintf(SETTINGS.uiFontFamilyName, sizeof(SETTINGS.uiFontFamilyName), "%s", name);
      SETTINGS.saveToFile();
    }
    rebuildSettings();
  });
}

void SettingsActivity::openSleepTimeoutPicker() {
  startActivityForResult(
      std::make_unique<IntervalSelectionActivity>(
          renderer, mappedInput, "SleepTimeoutInterval", StrId::STR_TIME_TO_SLEEP, SETTINGS.sleepTimeoutMinutes,
          CrossPointSettings::MIN_SLEEP_TIMEOUT_MINUTES, CrossPointSettings::MAX_SLEEP_TIMEOUT_MINUTES, 1, 5,
          StrId::STR_SLEEP_TIMER_VALUE_FORMAT, false, StrId::STR_SLEEP_NEVER),
      [this](const ActivityResult& result) {
        if (!result.isCancelled) {
          SETTINGS.sleepTimeoutMinutes = static_cast<uint8_t>(std::get<IntervalResult>(result.data).value);
          SETTINGS.saveToFile();
        }
        requestUpdate();
      });
}

std::string SettingsActivity::settingValueText(const SettingInfo& setting) {
  if (setting.action == SettingAction::UiFont) {
    const char* name = SETTINGS.uiFontFamilyName;
    return name[0] == '\0' ? tr(STR_DEFAULT_VALUE) : name;
  }
  if (setting.action == SettingAction::Plugins) return SETTINGS.pluginsEnabled ? tr(STR_ENABLED) : tr(STR_DISABLED);
  if (setting.type == SettingType::ENUM && setting.valuePtr != nullptr) {
    // Guard like the valueGetter branch below: a corrupt/migrated settings
    // byte must not index past the enum table.
    const uint8_t value = SETTINGS.*(setting.valuePtr);
    const auto enumLabels = setting.enumLabels();
    if (value >= enumLabels.size()) return "";
    return I18N.get(enumLabels[value]);
  }
  if (setting.type == SettingType::ENUM && setting.valueGetter) {
    const uint8_t value = setting.valueGetter();
    if (!setting.enumStringValues.empty() && value < setting.enumStringValues.size()) {
      return setting.enumStringValues[value];
    }
    const auto enumLabels = setting.enumLabels();
    if (value < enumLabels.size()) {
      return I18N.get(enumLabels[value]);
    }
    return "";
  }
  if (setting.type == SettingType::VALUE && setting.valuePtr != nullptr) {
    if (setting.nameId == StrId::STR_TIME_TO_SLEEP) {
      if (SETTINGS.sleepTimeoutMinutes >= CrossPointSettings::SLEEP_TIMEOUT_NEVER_MINUTES) {
        return tr(STR_SLEEP_NEVER);
      }
      char valueBuffer[32];
      snprintf(valueBuffer, sizeof(valueBuffer), tr(STR_SLEEP_TIMER_VALUE_FORMAT),
               static_cast<unsigned int>(SETTINGS.*(setting.valuePtr)));
      return valueBuffer;
    }
    return std::to_string(SETTINGS.*(setting.valuePtr));
  }
  return "";
}

void SettingsActivity::prepareRows() {
  for (size_t i = 0; i < settings.size(); i++) {
    const auto& setting = settings[i];
    const auto labels = setting.enumLabels();
    const bool checkbox = setting.type == SettingType::TOGGLE ||
                          (setting.type == SettingType::ENUM && setting.enumStringValues.empty() &&
                           labels.size() == 2 && labels[0] == StrId::STR_STATE_OFF && labels[1] == StrId::STR_STATE_ON);
    if (checkbox && (setting.valuePtr || setting.valueGetter)) {
      const bool checked = setting.valuePtr ? SETTINGS.*(setting.valuePtr) != 0 : setting.valueGetter() != 0;
      rowValues_[i].clear();
      setCheckboxRow(rowItems_[i], checked);
    } else {
      rowValues_[i] = settingValueText(setting);
      rowItems_[i].value = rowValues_[i].empty() ? nullptr : rowValues_[i].c_str();
    }
  }
}

MappedInputManager::Labels SettingsActivity::footerLabels() const {
  const auto* row = rowAt(selectedIndex());
  return mappedInput.mapLabels(tr(STR_BACK), row && row->opensPicker ? tr(STR_SELECT) : tr(STR_TOGGLE), tr(STR_DIR_UP),
                               tr(STR_DIR_DOWN));
}

bool SettingsActivity::buildRustScene(XpUiScene& scene) {
  SettingsRowsLock rows(rowsState, SettingsRowsLock::Owner::Render);
  if (rowsNeedRebuild) {
    rebuildRowItems();
    rowsNeedRebuild = false;
  }
  return SettingsUiActivity::buildRustScene(scene);
}

void SettingsActivity::render(RenderLock&& lock) {
  // Navigation publishes the section before its entry callback runs.
  if (!entryReady.load(std::memory_order_acquire)) return;
#if !FREEINK_UC8253_RESIDENT_ONLY
  if (std::exchange(redrawPopupBackground, false) && optionPopup.isActive()) {
    XpUiScene scene{};
    if (!buildRustScene(scene)) return;
    scene.refresh = XP_UI_NONE;
    if (!paintRustScene(scene)) return;
  }
#endif
  if (optionPopup.processOver(renderer, mappedInput, this)) return;
  SettingsUiActivity::render(std::move(lock));
}
