#pragma once
#include <algorithm>
#include <cassert>
#include <deque>
#include <functional>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#include "WString.h"

inline uint32_t now;
inline unsigned long millis() { return now; }
inline void delay(unsigned ms) { now += ms; }
inline void yield() {}
inline std::string hex(std::string_view s) {
  constexpr char digits[] = "0123456789abcdef";
  std::string out;
  for (unsigned char c : s) {
    out += digits[c >> 4];
    out += digits[c & 15];
  }
  return out;
}
inline std::string unhex(const std::string& s) {
  std::string out;
  for (size_t i = 0; i < s.size(); i += 2) out += char(strtol(s.substr(i, 2).c_str(), nullptr, 16));
  return out;
}
inline std::string bytes(const uint8_t* p, size_t n) {
  return n ? std::string(reinterpret_cast<const char*>(p), n) : "";
}
struct Pipe {
  std::string input, output;
  size_t split, cursor = 0, quota = SIZE_MAX;
  bool open = true;
  unsigned pause = 0;
  std::string stream;
  char mode = 0;
  bool connected() const { return open && !(mode == 'D' && cursor >= split); }

  size_t available() const {
    if (!connected() || (cursor >= split && now < pause)) return 0;
    return (cursor < split ? split : input.size()) - cursor;
  }
};
class Stream {
 public:
  virtual ~Stream() = default;
  virtual size_t write(const uint8_t*, size_t) = 0;
};
using IPAddress = unsigned;
struct NetworkClient : Stream {
  Pipe* p = nullptr;
  NetworkClient() = default;
  NetworkClient(Pipe* p) : p(p) {}
  explicit operator bool() const { return connected(); }
  bool connected() const { return p && p->connected(); }
  void stop() { p->open = false; }
  void clear() {}
  bool isSSE() const { return false; }
  void setTimeout(unsigned) {}
  unsigned getTimeout() const { return 5000; }
  void setNoDelay(bool) {}
  void flush() {}
  IPAddress remoteIP() { return 0; }
  size_t available() const { return p->available(); }
  int read() { return available() ? static_cast<uint8_t>(p->input[p->cursor++]) : -1; }
  int read(uint8_t* dest, size_t n) {
    if (!connected()) return -1;
    n = std::min(n, available());
    memcpy(dest, p->input.data() + p->cursor, n);
    p->cursor += n;
    return n;
  }
  size_t readBytes(uint8_t* b, size_t n) { return readBytes(reinterpret_cast<char*>(b), n); }
#ifdef SESSION_ORACLE
#include "Timed.inc"
#else
  size_t readBytes(char* dest, size_t n) {
    size_t i = 0;
    while (i < n && available()) i += read(reinterpret_cast<uint8_t*>(dest) + i, n - i);
    return i;
  }
  String readStringUntil(char delimiter) {
    String out;
    for (int c; (c = read()) >= 0 && c != delimiter;) out += char(c);
    return out;
  }
  size_t write(const uint8_t* b, size_t n) override {
    if (!connected()) return 0;
    size_t sent = std::min(n, p->quota);
    p->output.append(reinterpret_cast<const char*>(b), sent);
    p->quota -= sent;
    return sent;
  }
#endif
  size_t write(const char* b, size_t n) { return write(reinterpret_cast<const uint8_t*>(b), n); }
  size_t write(const char* b) { return write(b, strlen(b)); }
};
struct Listener {
#ifdef SESSION_ORACLE
  static constexpr bool timed = true;
#else
  static constexpr bool timed = false;
#endif
  inline static std::deque<Pipe*> pending;
  inline static std::deque<Pipe*> webSockets;
  std::deque<Pipe*>& queue;
  Listener(unsigned port = 0) : queue(port == 81 && timed ? webSockets : pending) {}
  void close() {}
  bool hasClient() { return !queue.empty(); }
  NetworkClient accept() {
    if (!hasClient()) return {};
    auto* p = queue.front();
    queue.pop_front();
    return p;
  }
  void begin() {}
  void end() {}
};
