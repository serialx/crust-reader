#pragma once
// The part of a file that GifCommon::Source reads.
#include <cstddef>
#include <cstdint>
#include <cstdlib>
struct HalFile {
  bool open = true;
  size_t size() const { return open ? 100 : (std::abort(), 0); }
  size_t position() const { return 0; }
  bool seek(size_t) { return true; }
  int read(uint8_t*, size_t) { return 0; }
};
void vTaskDelay(uint32_t);
