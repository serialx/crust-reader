#pragma once
#include "../../library_builder/stubs/HalStorage.h"
#undef Storage
struct SyncStorage : HalStorage {
  bool readBoundedFile(const char*, const std::string& path, size_t cap, std::string& out) {
    if (!exists(path.c_str()) || fake::fail(fake::failRead)) return false;
    const auto& bytes = fake::files[path]->bytes;
    if (bytes.size() > cap) return false;
    out.assign(bytes.begin(), bytes.end());
    return true;
  }
  bool writeFileAtomic(const char* path, const uint8_t* data, size_t size) {
    if (fake::fail(fake::failWrite) || fake::fail(fake::shortWrite)) return false;
    fake::add(path, std::string(reinterpret_cast<const char*>(data), size));
    return true;
  }
};
inline SyncStorage Storage;
