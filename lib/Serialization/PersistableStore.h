#pragma once

#include <Arduino.h>
#include <Logging.h>
#include <StoreJson.h>
#include <xp_settings.h>

#include <mutex>
#include <string>

class PersistableStoreBase;
extern "C" void xp_store_acquire(PersistableStoreBase*);
extern "C" bool xp_store_release(PersistableStoreBase*, bool);

class PersistableStoreBase {
  friend void xp_store_acquire(PersistableStoreBase*);
  friend bool xp_store_release(PersistableStoreBase*, bool);

 protected:
  PersistableStoreBase() = default;
  ~PersistableStoreBase() = default;

  // Serializes saveToFile/loadFromFile against each other across FreeRTOS
  // tasks, so the JSON snapshot cannot tear mid-serialize and two concurrent
  // saves cannot write their documents out of order. Concurrent saves are
  // reachable: the web server task saves settings while the main task can too.
  //
  // It is deliberately held across the SD write. That is safe only because the
  // read path does NOT take it — derived stores build their snapshots (e.g.
  // CrossPointSettings::statusBarSpec) unlocked. If you ever lock this mutex on
  // a read path, you put it on the render path and stall rendering behind SD
  // I/O, and you create a storeMutex/storageMutex ordering hazard. Don't.
  mutable std::mutex storeMutex;

  // fromJson() implementations call this (instead of saveToFile()) when the
  // on-disk JSON used a legacy shape that was upgraded in memory.
  // loadFromFile() performs the save after releasing storeMutex; calling
  // saveToFile() from inside fromJson() would deadlock on storeMutex.
  void requestResave() { resaveRequested = true; }

  // Derived settings use the tail padding. Keep both states in the original byte.
  bool resaveRequested : 1 = false;
  // A failed visit must also block a concurrent web save until a good reload.
  bool writeBlocked : 1 = false;

 public:
  static bool writeDocToFile(const char* path, store_bridge::Output& doc);

  void beginReaderSave(const char* path, void* storage, XpStoreSink* sink, XpStorePersistOps* file) const;
  static void endReaderSave(void* storage);

 protected:
  static std::string extractPassword(const XpStoreJsonOps& doc, bool& needsResave);
  static std::string extractPassword(const XpStoreJsonOps& doc, bool& needsResave, size_t maxLength, bool& valid);
};

template <typename T>
class PersistableStore : public PersistableStoreBase {
 protected:
  PersistableStore() = default;
  ~PersistableStore() = default;

 public:
  // Delete copy constructor and assignment
  PersistableStore(const PersistableStore&) = delete;
  PersistableStore& operator=(const PersistableStore&) = delete;

  static T& getInstance() {
    static T instance;
    return instance;
  }

  bool saveToFile() const {
    std::lock_guard<std::mutex> lock(storeMutex);
    if (writeBlocked) return false;
    store_bridge::Output doc;
    static_cast<const T*>(this)->toJson(doc.ops);
    return writeDocToFile(T::getFilePath(), doc);
  }

  bool loadFromFile() {
    // The Rust loader lends the parsed input under storeMutex. Only the
    // native record conversion can run between begin and finish.
    XpStoreLoad input;
    XpStoreJsonOps doc;
    const auto* path = T::getFilePath();
    if (!xp_store_begin_load(this, path, &input, &doc)) return false;
    bool resave = false;
    const bool ok = xp_store_finish_load(this, &input, static_cast<T&>(*this).fromJson(doc), &resave);
    if (resave && !saveToFile()) LOG_ERR("PERSIST", "Failed to resave %s after format update", path);
    return ok;
  }
};
