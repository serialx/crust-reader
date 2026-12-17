#pragma once
#include <xp_settings.h>

#include <string>
template <class T>
struct PersistableStore {
  static T& getInstance() {
    static T store;
    return store;
  }
  bool saveToFile() const { return true; }
  static std::string extractPassword(const XpStoreJsonOps&, bool&) { abort(); }
  void requestResave() { abort(); }
};
