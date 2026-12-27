#pragma once
#include <Arduino.h>
#include <fcntl.h>

#include <algorithm>
#include <cstring>
#include <map>
#include <vector>

namespace card {
inline std::map<std::string, std::string> files;
inline std::vector<std::string> trace;
inline std::string fault;
inline int renameCount;
inline void (*probe)() = nullptr;

inline void event(std::string_view op, const std::string& path, size_t n, bool ok = true) {
  Pause pause;
  ordered::io(op, path, n, ok);
  trace.push_back(std::string(op) + " " + path + " " + std::to_string(n) + (ok ? "" : " failed"));
}
inline size_t size(const std::string& path) { return files.contains(path) ? files.at(path).size() : 0; }

struct File {
  std::string path;
  size_t offset = 0;
  explicit operator bool() const { return !path.empty(); }
  size_t size() const { return card::size(path); }
  int read(char* data, size_t n) {
    Pause pause;
    if (probe && !offset) probe();
    if (fault == "read" || (fault == "cut" && offset)) {
      event("read", path, 0, false);
      return -1;
    }
    n = std::min(n, size() - offset);
    if (fault == "cut" || fault == "chunk") n = std::min<size_t>(n, 127);
    memcpy(data, files.at(path).data() + offset, n);
    offset += n;
    event("read", path, n);
    return n;
  }
  size_t print(const String& s) {
    Pause pause;
    if (probe) probe();
    size_t n = s.size();
    if (fault == "full") n = 0;
    if (fault == "short" && n) --n;
    files[path].assign(s.data(), n);
    event("write/" + std::to_string(s.size()), path, n, n == s.size());
    return n;
  }
  bool sync() {
    event("sync", path, size(), fault != "sync");
    return fault != "sync";
  }
  bool close() {
    event("close", path, size(), fault != "close");
    return fault != "close";
  }
};

struct Volume {
  bool exists(const char* p) {
    Pause pause;
    bool found = files.contains(p);
    event("exists", p, card::size(p), found);
    return found;
  }
  File open(const char* p, int mode) {
    Pause pause;
    bool write = mode != O_RDONLY;
    bool ok = write ? fault != "openw" : files.contains(p) && fault != "openr";
    if (write && ok) files[p].clear();
    event(write ? "openw" : "openr", p, size(p), ok);
    return {ok ? p : ""};
  }
  bool rename(const char* from, const char* to) {
    Pause pause;
    if (probe) probe();
    ++renameCount;
    bool ok = files.contains(from) && !files.contains(to) && fault != "rename" + std::to_string(renameCount) &&
              !(fault == "rollback" && renameCount >= 2);
    event("rename", std::string(from) + " " + to, size(from), ok);
    if (ok) {
      files[to] = std::move(files.at(from));
      files.erase(from);
    }
    return ok;
  }
  bool remove(const char* p) {
    Pause pause;
    bool ok = files.contains(p) && fault != "remove";
    event("remove", p, size(p), ok);
    if (ok) files.erase(p);
    return ok;
  }
};
}  // namespace card

using FsFile = card::File;
inline struct {
  explicit operator bool() const { return false; }
  void printf(const char*, ...) {}
} Serial;
inline unsigned long millis() { return 0; }
struct SDCardManager : card::Volume {
  bool initialized = true;
  card::Volume& vol() { return *this; }
  bool mkdir(const char* p) {
    card::Pause pause;
    card::event("mkdir", p, 0, card::fault != "mkdir");
    return card::fault != "mkdir";
  }
  String readFile(const char*);
  bool openFileForReadWithBackup(const char*, FsFile&);
  bool openFileForWrite(const char*, const char*, FsFile&);
  bool recoverWrittenFile(const char*);
  bool replaceFile(const char*, const char*);
  bool writeFile(const char*, const String&);
};
inline SDCardManager Storage;
