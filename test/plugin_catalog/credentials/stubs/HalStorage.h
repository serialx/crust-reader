#pragma once
// The plugin_policy memory card, with readBoundedFile replaced by the shipping
// body from lib/hal/HalStorage.cpp (run.py copies it into ShippingStorage.inc).
#define readBoundedFile readBoundedFileModel
#include "../../../plugin_policy/stubs/HalStorage.h"
#undef readBoundedFile
#include <Logging.h>
#include <esp_heap_caps.h>
struct ShippingStorage : StorageType {
  using StorageType::openFileForRead;
  // HalStorage's std::string overload.
  bool openFileForRead(const char* module, const std::string& path, HalFile& file) {
    return StorageType::openFileForRead(module, path.c_str(), file);
  }
#include "ShippingStorage.inc"
  // Install and removal leaves the credential cases never reach; recorded only.
  bool mkdir(const char* p) {
    oracle::record("mkdir %s", p);
    return oracle::dirs.insert(p).second;
  }
  bool rmdir(const char* p) {
    oracle::record("rmdir %s", p);
    return oracle::dirs.erase(p);
  }
  bool removeDir(const char* p) {
    oracle::record("remove-dir %s", p);
    return oracle::dirs.erase(p);
  }
  bool replaceFile(const char* from, const char* to) {
    oracle::record("replace %s %s", from, to);
    return false;
  }
};
inline ShippingStorage shippingStorage;
#define Storage shippingStorage
