#pragma once

#include <PersistableStore.h>

#define ARDUINO 1
#include <KOReaderCredentialStore.cpp>
#undef ARDUINO
#undef KOREADER_STORE

// The corpus drives multiple loads, unlike device startup. Keep one binding
// and run each visit under the actual device file lock.
struct LiveSync : ko::View {
  LiveSync() { ko::init(); }
  operator PersistableStoreBase&() { return ko::file(); }
  static auto getFilePath() { return ko::path; }
  static bool saveToFile() { return ko::file().migrate(); }
  static bool loadFromFile() {
    XpStoreLoad input;
    XpStoreJsonOps doc;
    if (!xp_store_begin_load(&ko::file(), ko::path, &input, &doc)) return false;
    ko::read(doc);
    bool again = false;
    const bool ok = xp_store_finish_load(&ko::file(), &input, true, &again);
    if (again && !saveToFile()) LOG_ERR("PERSIST", "Failed to resave %s after format update", ko::path);
    return ok;
  }
  static void clearCredentials() {
    ko::text().username.clear();
    ko::text().password.clear();
    saveToFile();
    LOG_DBG("KRS", "Cleared KOReader credentials");
  }
};
inline LiveSync& liveSync() {
  static LiveSync view;
  return view;
}
#define KOREADER_STORE liveSync()
