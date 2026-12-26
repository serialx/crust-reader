#pragma once
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <map>
#include <string>
#include <utility>
#include <vector>

#include "../../hal_fake_strict.h"

using std::string;
using std::string_view;
inline std::map<string, string> card;
inline std::map<int, string> handles;
inline int serial, countOps, failAt, yields;
inline string fault;
inline bool refuseCleanup;
inline bool batchActive;
inline void dump(string_view tag, string_view data) {
  printf("%.*s %zu ", int(tag.size()), tag.data(), data.size());
  static const char digits[] = "0123456789abcdef";
  for (unsigned char c : data) {
    putchar(digits[c >> 4]);
    putchar(digits[c & 15]);
  }
  puts("");
}
inline bool fail(const char* op, size_t n = 0) {
  bool refused = ++countOps == failAt;
  printf("attempt %d %s %zu %d\n", countOps, op, n, refused);
  return refused;
}
inline void checkpoint() {
  printf("yield %zu\n", handles.size());
  ++yields;
  for (auto& [id, path] : handles) {
    printf("held %d ", id);
    dump("path", path);
  }
  assert(handles.size() == 2);
}
constexpr int O_WRITE = 1, O_CREAT = 2, O_TRUNC = 4, O_RDWR = 8, O_AT_END = 16;
struct HalFile {
  // Keep even unsuccessful opens distinguishable from a moved-from handle.
  hal_fake::Impl impl;
  int id = 0;
  size_t at = 0;
  HalFile() = default;
  explicit HalFile(const string& path) : impl(true) {
    if (card.contains(path)) {
      id = ++serial;
      handles[id] = path;
    }
    printf("handle %d\n", id);
  }
  HalFile(HalFile&& other) noexcept : impl(std::move(other.impl)), id(std::exchange(other.id, 0)), at(other.at) {}
  HalFile& operator=(HalFile&& other) noexcept {
    drop();
    impl = std::move(other.impl);
    id = std::exchange(other.id, 0);
    at = other.at;
    return *this;
  }
  void drop() {
    if (id) {
      printf("drop %d\n", fault == "release" && handles.size() >= 2 ? handles.begin()->first : id);
      assert(handles.erase(id) == 1);
      id = 0;
    }
  }
  ~HalFile() { drop(); }
  explicit operator bool() const { return id != 0; }
  const string& path() const {
    hal_fake::requireImpl(impl, "handle", "");
    return handles.at(id);
  }
  string& data() const { return card.at(path()); }
  bool close() {
    hal_fake::requireImpl(impl, "close", "");
    printf("close %d\n", id);
    drop();
    return !fail("close");
  }
  size_t position() const {
    printf("pos %d %zu\n", id, at);
    return at;
  }
  size_t fileSize() const {
    auto n = data().size();
    printf("size %d %zu\n", id, n);
    return n;
  }
  bool seekSet(size_t pos) {
    printf("seek %d\n", id);
    if (fail("seek", pos) || pos > data().size()) return false;
    at = pos;
    return true;
  }
  bool seek(size_t pos) { return seekSet(pos); }
  int read(void* out, size_t n) {
    printf("read %d %zu\n", id, at);
    if (fail("read", n)) return -1;
    auto s = string_view(data()).substr(at, n);
    if (!s.empty()) memcpy(out, s.data(), s.size());
    dump("got", s);
    at += s.size();
    return int(s.size());
  }
  int read() {
    unsigned char c;
    return read(&c, 1) == 1 ? c : -1;
  }
  size_t write(const void* p, size_t n) {
    printf("write %d %zu\n", id, at);
    dump("offer", {static_cast<const char*>(p), n});
    if (fail("write", n) || refuseCleanup) n /= 2;
    data().replace(at, n, static_cast<const char*>(p), n);
    if (fault == "offset" && path().ends_with(".qidx") && at == 24 && n) data()[at] ^= 1;
    at += n;
    return n;
  }
  size_t write(uint8_t byte) { return write(&byte, 1); }
  bool truncate(size_t n) {
    if (fail("truncate", n)) return false;
    data().resize(n);
    return true;
  }
  bool isDirectory() const { return data() == "<DIR>"; }
  void rewindDirectory() {
    printf("rewind %d\n", id);
    at = 0;
  }
  size_t getName(char* out, size_t cap) {
    const auto& name = path();
    auto part = name.substr(name.rfind('/') + 1, cap - 1);
    if (fail("name", cap)) part.clear();
    dump("name", part);
    memcpy(out, part.c_str(), part.size() + 1);
    return part.size();
  }
  HalFile openNextFile() {
    size_t i = 0;
    auto prefix = path() + "/";
    if (!fail("next", id))
      for (const auto& [name, value] : card) {
        if (!name.starts_with(prefix) || name.find('/', prefix.size()) != string::npos) continue;
        if (i++ == at) {
          ++at;
          dump("next", name);
          return HalFile(name);
        }
      }
    return HalFile("");
  }
};
struct HalStorage {
  HalFile open(const char* path, int flags = 0) {
    dump("open", path);
    if (fail("open", flags)) return HalFile("");
    if (flags & O_CREAT) card.try_emplace(path);
    if (flags & O_TRUNC) card.at(path).clear();
    HalFile out(path);
    if (out && (flags & O_AT_END)) out.at = out.data().size();
    return out;
  }
  bool exists(const char* path) {
    dump("exists", path);
    return !fail("exists") && card.contains(path);
  }
  bool remove(const char* path) {
    dump("remove", path);
    return !fail("remove") && !refuseCleanup && card.erase(path);
  }
  bool openFileForRead(const char* tag, const char* path, HalFile& out) {
    dump("module", tag);
    out = open(path);
    return bool(out);
  }
  bool openFileForRead(const char* tag, const string& path, HalFile& out) {
    return openFileForRead(tag, path.c_str(), out);
  }
  bool openFileForWrite(const char* tag, const string& path, HalFile& out) {
    dump("module", tag);
    out = open(path.c_str(), O_WRITE | O_CREAT | O_TRUNC);
    return bool(out);
  }
};
inline HalStorage Storage;
