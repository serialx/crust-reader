#pragma once
#include <cstddef>

namespace probe {
void mark(char op, size_t n);
inline size_t available, largest, failClient;
}  // namespace probe
struct HalMemory {
  struct Heap {
    size_t freeBytes, largestBlockBytes;
  };
  static Heap getDefaultHeap() {
    probe::mark('H', probe::available);
    return {probe::available, probe::largest};
  }
};
struct Esp {
  unsigned getFreeHeap() { return probe::available; }
};
inline Esp ESP;
