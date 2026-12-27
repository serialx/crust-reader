#pragma once
#include <PersistableStore.h>

#include <cstdint>
#include <string>

#include "SleepImageCycle.h"

extern "C" bool xp_state_persist(const XpStoreJsonOps* input);
extern "C" PersistableStoreBase* xp_state_file();

// Synchronous view of settings::State for setup and the sleep entry points.
// Only the path needs native construction, for the existing string allocator.
struct CrossPointState {
  SleepImageCycle sleepCycle;
  SleepImageCycle overlayCycle;
  uint8_t readerActivityLoadCount = 0;
  bool lastSleepFromReader = false;
  bool showBootScreen = true;
  std::string openEpubPath;

  static const char* getFilePath() { return "/.crosspoint/state.json"; }
  static CrossPointState& getInstance();
  static bool saveToFile() { return xp_state_persist(nullptr); }
  static bool loadFromFile() {
    // Setup already owns the input slot. Rust borrows the parsed document
    // under the file lock. This record never requests a migration write.
    auto* file = xp_state_file();
    XpStoreLoad slot;
    XpStoreJsonOps doc;
    if (!xp_store_begin_load(file, getFilePath(), &slot, &doc)) return false;
    bool resave = false;
    return xp_store_finish_load(file, &slot, xp_state_persist(&doc), &resave);
  }
};

#define APP_STATE CrossPointState::getInstance()
