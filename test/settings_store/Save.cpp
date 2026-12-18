#include <HalStorage.h>

#include <cstring>
#include <iostream>

#include "SaveList.h"
#ifndef SAVE_PARENT
#include <xp_ui_settings.h>
#endif

extern "C" {
volatile uint64_t mbedtls_ct_zero = 0;
bool xp_test_settings_save();
}

namespace PluginLocations {
bool anyPluginInstalledOnDisk() { return false; }
}  // namespace PluginLocations

static bool save() {
#ifdef SAVE_PARENT
  return SETTINGS.saveToFile();
#else
  return xp_test_settings_save();
#endif
}

static void changeAll() {
  auto change = [](const SettingInfo& field) {
    if (field.valuePtr) {
      auto& value = SETTINGS.*field.valuePtr;
      value = field.type == SettingType::VALUE
                  ? (value == field.valueRange.min ? field.valueRange.max : field.valueRange.min)
                  : !value;
    }
  };
  forEachBaseSetting(change);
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

int main(int argc, char** argv) {
  if (argc != 2) return 1;
  const std::string mode = argv[1];
  store_test::hasHome = mode == "touch";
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
#ifndef SAVE_PARENT
  // Probe every smaller capacity as well as the shipping bound. No partial view is valid.
  uintptr_t storage[12];
  XpStoreSink sink;
  XpStorePersistOps file;
  XP_SETTINGS_STORAGE.begin(storage, &sink, &file);
  XpStoreSettings tail;
  XpSettingsValue values[96];
  const uint8_t* base;
  const void* ble;
  const auto count = XP_SETTINGS_STORAGE.fields(values, 96, &tail, &base, &ble);
  if (!count || count > 96) return 6;
  for (size_t n = 0; n <= 96; ++n) {
    if (XP_SETTINGS_STORAGE.fields(values, n, &tail, &base, &ble) != (n < count ? SIZE_MAX : count)) return 7;
  }
  XP_SETTINGS_STORAGE.end(storage, true);
#endif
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
