#pragma once
#include <algorithm>
#include <cstring>
#include <map>
#include <string>
inline std::map<std::string, std::string> files;
struct HalFile {
  std::string path;
  bool isOpen() const { return !path.empty(); }
  void close() { path.clear(); }
  void flush() {}
  int read(void* out, size_t n) {
    auto& data = files.at(path);
    n = std::min(data.size(), n);
    memcpy(out, data.data(), n);
    return n;
  }
  size_t write(const uint8_t* p, size_t n) {
    files[path].append(reinterpret_cast<const char*>(p), n);
    return n;
  }
};
inline bool failReplace;
inline struct {
  bool openFileForWrite(const char*, const std::string& path, HalFile& f) {
    files[f.path = path].clear();
    return true;
  }
  bool openFileForRead(const char*, const std::string& path, HalFile& f) { return files.contains(f.path = path); }
  bool remove(const std::string& p) { return files.erase(p); }
  bool replaceFile(const std::string& from, const std::string& to) {
    if (failReplace) return false;
    files[to] = files.at(from);
    return remove(from);
  }
  bool readBoundedFile(const char*, const std::string&, size_t, std::string&) { abort(); }
  bool readFileToString(const char*, const std::string&, size_t, std::string&) { abort(); }
  bool writeFile(const char*, const std::string&) { abort(); }
} Storage;
