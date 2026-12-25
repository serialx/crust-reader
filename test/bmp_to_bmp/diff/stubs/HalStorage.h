#pragma once
// A file in memory that records every call and can refuse one of them.
#include <Print.h>

#include <algorithm>
#include <cstdint>
#include <cstdlib>
#include <cstring>

#include "../trace.h"

class HalFile {
 public:
  bool isOpen() const { return trace.open; }
  explicit operator bool() const { return isOpen(); }
  bool seek(size_t at) { return seek64(at); }
  bool seek64(uint64_t at) {
    const bool ok = !trace.refuse('S', at) && at <= size();
    if (ok) trace.position = at;
    return trace.result(ok);
  }
  bool seekCur(int64_t bytes) {
    const uint64_t at = trace.position + bytes;
    const bool ok = !trace.refuse('C', bytes) && at <= size();
    if (ok) trace.position = at;
    return trace.result(ok);
  }
  int read() {
    uint8_t byte;
    return take(&byte, 1, 'B') == 1 ? byte : -1;
  }
  int read(void* dest, size_t count) { return take(dest, count, 'R'); }
  size_t write(const uint8_t*, size_t) { std::abort(); }
  uint64_t fileSize64() {
    trace.refuse('Z', 0);
    return size();
  }

 private:
  static uint64_t size() { return std::max<uint64_t>(trace.size, trace.bytes->size()); }
  int take(void* dest, size_t count, char op) {
    if (trace.refuse(op, count)) return static_cast<int>(trace.result(op == 'B' ? 0 : -1));
    const size_t got = std::min<uint64_t>(count, size() - trace.position);
    const size_t real = trace.position < trace.bytes->size() ? trace.bytes->size() - trace.position : 0;
    memset(dest, 0, got);
    memcpy(dest, trace.bytes->data() + (real ? trace.position : 0), std::min(real, got));
    trace.position += got;
    return static_cast<int>(trace.result(got));
  }
};

struct HalStorage {
  bool openFileForRead(const char*, const char*, HalFile&) { std::abort(); }
};
inline HalStorage Storage;
