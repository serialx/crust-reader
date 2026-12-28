#pragma once
#include <esp_heap_caps.h>

#include <cstdint>
#include <cstdlib>
#include <memory>

// The X3 has no PSRAM. Leave unserved heap probes as named stops.
// Definition lookup exposes two 32-bit counts even on a wide host.
class HalMemory {
 public:
  struct HeapStats {
    size_t freeBytes, totalBytes, minFreeBytes, largestBlockBytes;
  };
  struct DefinitionHeap {
    uint32_t freeBytes, largestBlockBytes;
  };
  static uint32_t checkedBytes(size_t bytes) {
    if (bytes > UINT32_MAX) std::abort();
    return static_cast<uint32_t>(bytes);
  }
  static DefinitionHeap getDefaultHeap() {
    return {checkedBytes(heap_caps_get_free_size(MALLOC_CAP_DEFAULT)),
            checkedBytes(heap_caps_get_largest_free_block(MALLOC_CAP_DEFAULT))};
  }
  static HeapStats getInternalHeap();
  static HeapStats getPsramHeap() { return {}; }
  struct PsramDeleter {
    void operator()(uint8_t*) const;
  };
  using PsramBuffer = std::unique_ptr<uint8_t[], PsramDeleter>;
  static PsramBuffer allocatePsram(size_t);
};
