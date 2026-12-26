#pragma once

#include <PersistableStore.h>

// Run the product load, save and SDK string leaves with the fault-injecting
// file system. Only the test oracle needs the old template-shaped interface.
#define ARDUINO 1
#include "../../lib/KOReaderSync/KOReaderCredentialStore.cpp"
#undef ARDUINO
#undef KOREADER_STORE

struct DeviceSync {
  static DeviceSync& getInstance() {
    static DeviceSync instance;
    return instance;
  }
  DeviceSync() {
    store_test::files[ko::path] = "{}";
    ko::load();
    if (store_test::files[ko::path] != wire_test::write(ko::write)) std::abort();
  }
  static auto getFilePath() { return ko::path; }
  static void toJson(const XpStoreJsonOps& ops) { ko::write(ops); }
  static bool saveToFile() { return ko::file().migrate(); }
  static bool loadFromFile() {
    XpStoreLoad input;
    XpStoreJsonOps doc;
    if (!xp_store_begin_load(&ko::file(), ko::path, &input, &doc)) return false;
    ko::read(doc);
    bool again = false;
    return xp_store_finish_load(&ko::file(), &input, true, &again);
  }
  static void setCredentials(const std::string& a, const std::string& b) {
    ko::xp_ko_store_assign(XP_SYNC_STORE_USERNAME, 0, syncSpan(a));
    ko::xp_ko_store_assign(XP_SYNC_STORE_PASSWORD, 0, syncSpan(b));
  }
  static void setServerUrl(const std::string& s) { ko::xp_ko_store_assign(XP_SYNC_STORE_SERVER_URL, 0, syncSpan(s)); }
  static void setCustomHeader(unsigned i, const std::string& a, const std::string& b) {
    ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER0_NAME + i * 2, 0, syncSpan(a));
    ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER0_VALUE + i * 2, 0, syncSpan(b));
  }
};
