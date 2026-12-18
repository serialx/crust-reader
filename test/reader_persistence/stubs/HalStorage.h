#pragma once
#include <Arduino.h>

#include <algorithm>
#include <cstring>
#include <map>
#include <vector>

#include "../../hal_fake_strict.h"

namespace store_test {
inline std::map<std::string, String> files;
inline std::vector<std::string> io;
inline bool failWrite = false;
inline bool interruptWrite = false;
inline int failAt = 0, writes = 0;
inline bool failMkdir = false;
inline bool failRead = false;
}  // namespace store_test
class HalFile {
 public:
  std::vector<uint8_t> bytes;
  size_t pos = 0;
  int readLimit = -1;
  size_t writeLimit = SIZE_MAX;
  bool failSeek = false;
  hal_fake::Impl hasImpl;  // Stands in for HalFile::impl: a move leaves the source without one.
  // Marks the handle opened; this stub has no storage to open it against.
  void open() { hasImpl = true; }
  size_t position() const {
    hal_fake::requireImpl(hasImpl, "position", "");
    return pos;
  }
  int available() const {
    hal_fake::requireImpl(hasImpl, "available", "");
    return static_cast<int>(bytes.size() - std::min(pos, bytes.size()));
  }
  int read(void* p, size_t n) {
    hal_fake::requireImpl(hasImpl, "read", "");
    store_test::io.push_back("read:" + std::to_string(n));
    if (readLimit == 0) return -1;
    if (readLimit > 0) n = std::min(n, static_cast<size_t>(readLimit));
    n = std::min(n, bytes.size() - std::min(pos, bytes.size()));
    if (n) memcpy(p, bytes.data() + pos, n);
    pos += n;
    return static_cast<int>(n);
  }
  size_t write(const void* p, size_t n) {
    hal_fake::requireImpl(hasImpl, "write", "");
    store_test::io.push_back("write:" + std::to_string(n));
    n = std::min(n, writeLimit);
    bytes.resize(std::max(bytes.size(), pos + n));
    if (n) memcpy(bytes.data() + pos, p, n);
    pos += n;
    return n;
  }
  bool seek(size_t n) {
    hal_fake::requireImpl(hasImpl, "seek", "");
    store_test::io.push_back("seek:" + std::to_string(n));
    if (failSeek) return false;
    pos = n;
    return true;
  }
};
struct TestStorage {
  bool mkdir(const char* p) {
    store_test::io.push_back(std::string("mkdir:") + p);
    return !store_test::failMkdir;
  }
  bool exists(const char* p) {
    store_test::io.push_back(std::string("exists:") + p);
    return store_test::files.count(p);
  }
  String readFile(const char* p) {
    store_test::io.push_back(std::string("readFile:") + p);
    return store_test::failRead ? String{} : store_test::files[p];
  }
  bool writeFile(const char* p, const String& s) {
    store_test::io.push_back(std::string("writeFile:") + p);
    if (++store_test::writes == store_test::failAt || store_test::failWrite) return false;
    if (store_test::interruptWrite) {
      store_test::files[p] = s.substr(0, s.size() / 2);
      return false;
    }
    store_test::files[p] = s;
    return true;
  }
};
inline TestStorage Storage;
