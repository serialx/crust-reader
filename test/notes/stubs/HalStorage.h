#pragma once
#include <cassert>
#include <cstring>
#include <string>
#include <vector>
namespace fixture {
struct Card {
  std::string bytes;
  std::vector<std::string> events;
  int fault = -1;
  size_t position = 0;
  bool event(const std::string& name, size_t n = 0) {
    events.push_back(name + ":" + std::to_string(n));
    return int(events.size()) != fault;
  }
  bool operator==(const Card&) const = default;
};
inline Card card;
}  // namespace fixture
struct HalFile {
  bool open = false;
  explicit operator bool() const { return open; }
  size_t fileSize() {
    fixture::card.event("size");
    return fixture::card.bytes.size();
  }
  bool seek(size_t at) {
    auto& c = fixture::card;
    if (!c.event("seek", at)) return false;
    c.position = at;
    return true;
  }
  int read() {
    auto& c = fixture::card;
    return c.event("last") ? (unsigned char)c.bytes.at(c.position++) : -1;
  }
  int read(void* out, size_t n) {
    auto& c = fixture::card;
    if (!c.event("read", n)) return -1;
    assert(n <= c.bytes.size() - c.position);
    memcpy(out, c.bytes.data() + c.position, n);
    c.position += n;
    return n;
  }
  size_t write(const char* bytes, size_t n) {
    auto& c = fixture::card;
    if (!c.event(std::string("write:") + std::string(bytes, n), n)) n /= 2;
    c.bytes.replace(c.position, n, bytes, n);
    c.position += n;
    return n;
  }
  size_t write(uint8_t byte) {
    auto& c = fixture::card;
    if (!c.event("byte", byte)) return 0;
    c.bytes.push_back(byte);
    ++c.position;
    return 1;
  }
  bool truncate(size_t n) {
    auto& c = fixture::card;
    if (!c.event("truncate", n)) return false;
    c.bytes.resize(n);
    return true;
  }
  bool close() { return fixture::card.event("close"); }
};
inline struct Disk {
  HalFile open(const char* path, int flags) {
    auto& c = fixture::card;
    c.position = c.bytes.size();
    return {c.event(path, flags)};
  }
} Storage;
