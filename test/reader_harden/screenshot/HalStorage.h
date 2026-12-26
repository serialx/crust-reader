#pragma once
#include <cassert>
#include <cstdint>
#include <string>
#include <vector>

enum class Fault { None, Missing, Open, Header, Body, Paint, Close, Store };
inline Fault fault;
inline std::vector<std::string> events;
inline std::vector<uint8_t> bytes;
inline std::vector<size_t> writes;
inline std::string path;
inline bool openFile;
inline size_t failWrite;
inline unsigned long millis() { return 123; }
inline void delay(uint32_t ms) {
  assert(ms == 1000);
  events.emplace_back("delay");
}

struct HalFile {
  ~HalFile() { assert(!openFile); }
  size_t write(const uint8_t* data, size_t count) {
    assert(openFile);
    writes.push_back(count);
    if (writes.size() == failWrite || fault == (bytes.empty() ? Fault::Header : Fault::Body)) --count;
    bytes.insert(bytes.end(), data, data + count);
    return count;
  }
  bool close() {
    assert(openFile);
    events.emplace_back("close");
    openFile = false;
    return fault != Fault::Close;
  }
};
struct FakeStorage {
  bool exists(const char*) { return false; }
  bool mkdir(const char* dir) {
    assert(std::string(dir) == "/screenshots/A-B-C");
    events.emplace_back("mkdir");
    return true;
  }
  bool openFileForWrite(const char*, const char* name, HalFile&) {
    events.emplace_back("open");
    path = name;
    openFile = fault != Fault::Open;
    return openFile;
  }
  void remove(const char* name) {
    assert(!openFile && name == path);
    events.emplace_back("remove");
    bytes.clear();
  }
};
inline FakeStorage Storage;
