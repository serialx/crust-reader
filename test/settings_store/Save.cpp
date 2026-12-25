#include <BoardConfig.h>
#include <HalStorage.h>
#include <I18n.h>

#include <cstring>
#include <iostream>

#include "KOReaderCredentialStore.h"
#include "Logging.h"
#ifdef SAVE_PARENT
#include "CrossPointSettings.h"
#else
#include <xp_ui_settings.h>

#include "StoreTestBoard.h"
#endif
#include <xp_settings_table.h>

extern "C" {
volatile uint64_t mbedtls_ct_zero = 0;
bool xp_test_settings_save();
}

#ifdef SAVE_PARENT
namespace PluginLocations {
bool anyPluginInstalledOnDisk() { return false; }
}  // namespace PluginLocations
#endif

#ifndef SAVE_PARENT
// The build flags that save.py gave the parent.
constexpr uint32_t SAVE_FACTS = store_test::bit(XP_SETTINGS_FADING_FIX) | store_test::bit(XP_SETTINGS_LIGHT_BUILD) |
                                store_test::bit(XP_SETTINGS_WARM_BUILD) | store_test::bit(XP_SETTINGS_HAPTIC_BUILD) |
                                store_test::bit(XP_SETTINGS_SLIDE_BUILD) | store_test::bit(XP_SETTINGS_LIGHT);
#endif

static bool save() {
#ifdef SAVE_PARENT
  return SETTINGS.saveToFile();
#else
  return xp_test_settings_save();
#endif
}

// Every single-byte field gets another value that loading accepts.
static void changeAll() {
  struct Range {
    const char* field;
    uint8_t min, max;
  };
  static constexpr Range ranges[] = {{"wordSpacing", 50, 200},         {"screenMargin", 5, 40},
                                     {"paragraphIndentSpaces", 0, 5},  {"sleepTimeoutMinutes", 1, 31},
                                     {"frontlightBrightness", 0, 100}, {"frontlightWarmth", 0, 100},
                                     {"clockUtcOffsetQ", 0, 104},      {"clockTimezone", 0, 255}};
  auto change = [](const char* field, uint8_t& value) {
    for (const auto& range : ranges) {
      if (!strcmp(field, range.field)) {
        value = value == range.min ? range.max : range.min;
        return;
      }
    }
    value = !value;
  };
#define CHANGE(field, offset, size) \
  if constexpr (size == 1) change(#field, reinterpret_cast<uint8_t&>(SETTINGS.field));
  XP_SETTINGS_FIELDS(CHANGE)
#undef CHANGE
  auto& s = SETTINGS;
  strcpy(s.opdsDownloadFolder, "Books/한글\"");
  strcpy(s.sdFontFamilyName, "Test");
  strcpy(s.uiFontFamilyName, "Test UI");
  strcpy(s.dictionaryName, "Test dictionary");
  s.frontButtonBack = 3;
  s.frontButtonConfirm = 2;
  s.frontButtonLeft = 1;
  s.frontButtonRight = 0;
  s.fontPointSize = 18;
  s.longPressMenuFunction = 2;
  s.shortPwrBtn = 2;
  s.doublePwrBtn = 3;
  s.language = static_cast<uint8_t>(Language::FR);
  s.keyboardLayouts = 17;
  s.ble.enabled = 1;
  s.ble.pick = 0;
  strcpy(s.ble.peerAddr, "01:02:03:04:05:06");
  strcpy(s.ble.peerName, "Test \"remote\"");
  s.ble.prevKeyUsage = 80;
  s.ble.nextKeyUsage = 79;
  s.ble.remoteCount = 1;
  auto& remote = s.ble.remotes[0];
  strcpy(remote.addr, s.ble.peerAddr);
  remote.count = 1;
  remote.bindings[0] = 1;
}

// Load each input line over the defaults. Print the result, the log and the
// complete file that a save writes afterwards.
static int loads() {
  const size_t size = &SETTINGS.quickResumeSleepScreen + 1 - &SETTINGS.vibration;
  std::string defaults(reinterpret_cast<const char*>(&SETTINGS.vibration), size);
  const auto path = SETTINGS.getFilePath();
  for (std::string line; std::getline(std::cin, line);) {
    memcpy(&SETTINGS.vibration, defaults.data(), size);
    store_test::logs.clear();
    store_test::files[path] = line;
    std::cout << SETTINGS.loadFromFile();
    for (const auto& log : store_test::logs) std::cout << '|' << log;
    std::cout << (store_test::files[path] == line ? "|kept\n" : "|rewritten\n");
    if (!save()) return 20;
    std::cout << store_test::files[path] << '\n';
  }
  return 0;
}

int main(int argc, char** argv) {
  if (argc != 2) return 1;
  const std::string mode = argv[1];
  if (mode == "load" || mode == "load-touch") {
    store_test::hasHome = mode == "load-touch";
#ifndef SAVE_PARENT
    store_test::facts = SAVE_FACTS;
#endif
    return loads();
  }
  store_test::hasHome = mode == "touch";
#ifndef SAVE_PARENT
  store_test::facts = SAVE_FACTS;
#endif
  auto& sync = KOREADER_STORE;
  auto& files = store_test::files;
  const auto settingsPath = SETTINGS.getFilePath();
  const auto syncPath = sync.getFilePath();
  std::string settings, credentials;
  if (std::getline(std::cin, settings) && std::getline(std::cin, credentials)) {
    files[settingsPath] = settings;
    files[syncPath] = credentials;
    std::cout << SETTINGS.loadFromFile() << sync.loadFromFile() << '\n';
    for (const auto& op : store_test::io) std::cout << op << '\n';
  } else if (mode != "defaults") {
    changeAll();
    sync.setCredentials("fixture", "synthetic");
    sync.setCustomHeader(0, "X-Test", "first");
    sync.setCustomHeader(1, "X-Other", "second");
    sync.setServerUrl("https://example.org/");
    sync.setServerType(KOReaderServerType::OTHER);
    sync.setMatchMethod(DocumentMatchMethod::BINARY);
    sync.setSyncBehavior(KOReaderSyncBehavior::ASK_EVERY_TIME);
    sync.setSendMetadata(false);
    sync.setSyncClippings(true);
    sync.setSyncOnSleep(true);
  }
  store_test::io.clear();
  if (!sync.saveToFile()) return 2;
  for (const auto& op : store_test::io) std::cout << op << '\n';
  const std::string savedSync = files[syncPath];
  store_test::io.clear();
  String::appendCalls = 0;
  if (!save() || files[syncPath] != savedSync) return 3;
  for (const auto& op : store_test::io) std::cout << op << '\n';
  std::cout << files[settingsPath] << '\n' << files[syncPath] << '\n';
  const int calls = String::appendCalls;
#ifndef SAVE_PARENT
  // A child return saves even after Back. It must not touch the sync store.
  const auto saved = files[settingsPath];
  const auto writes = store_test::io;
  for (int action : {XP_UI_SETTINGS_ACTION_LANGUAGE, XP_UI_SETTINGS_ACTION_CLOCK_SETTINGS,
                     XP_UI_SETTINGS_ACTION_CUSTOMISE_STATUS_BAR}) {
    store_test::io.clear();
    const auto result = xp_ui_settings_menu_edit(XP_UI_SETTINGS_CHILD_RETURN, action, 0, nullptr);
    if (result.invalidate != (action == XP_UI_SETTINGS_ACTION_LANGUAGE) || files[settingsPath] != saved ||
        store_test::io != writes || files[syncPath] != savedSync)
      return 8;
  }
  if (mode == "defaults") {
    XpUiSettingsWrite zone{&SETTINGS.clockTimezone, 1, nullptr};
    store_test::io.clear();
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_TIMEZONE, -1, 50, &zone);
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_SYNC, 0, 0, nullptr);
    if (!store_test::io.empty() || files[settingsPath] != saved) return 9;
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_TIMEZONE, 3, 50, &zone);
    if (SETTINGS.clockTimezone != 3 || store_test::io != writes) return 10;
    XpUiSettingsWrite bar{&SETTINGS.statusBarTitle, 1, nullptr};
    store_test::io.clear();
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_STATUS_BAR, XP_UI_SETTINGS_STATUS_TITLE, *bar.field, &bar);
    if (!store_test::io.empty()) return 11;
    xp_ui_settings_menu_edit(XP_UI_SETTINGS_PICK_STATUS, 2, 0, &bar);
    if (SETTINGS.statusBarTitle != 2 || store_test::io != writes) return 12;
    const auto edited = files[settingsPath];
    if (!SETTINGS.saveToFile() || files[settingsPath] != edited) return 13;
  }
#endif
  if (mode == "changed") {
    files[settingsPath] = "previous";
    for (int i = 0; i < calls; ++i) {
      String::appendCalls = 0;
      String::failAppendAt = i;
      if (save() || files[settingsPath] != "previous") return 4;
    }
    String::failAppendAt = -1;
    store_test::failWrite = true;
    if (save() || files[settingsPath] != "previous") return 5;
  }
}
