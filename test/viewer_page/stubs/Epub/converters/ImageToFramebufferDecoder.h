#pragma once
#include <cstddef>
#include <cstdint>
struct ResidentPixelOutput {
  void* context;
  bool (*io)(void*, uint32_t, const uint8_t*, size_t);
  mutable bool shortage = false;
};
