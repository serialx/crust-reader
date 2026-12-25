#pragma once
#include <xp_ffi.h>

#include "../bmp_to_bmp/diff/trace.h"

struct PageCase {
  std::vector<uint8_t> bytes;  // a BMP, or empty for a picture decoder
  XpGlyphTarget target{};
  int x = 0, y = 0, width = 0, height = 0;
  bool gray = false, absolute = false, original = false, inverted = false;
  bool dithered = false;  // open with dithering, else dither while packing
  bool hints = false;
  bool again = false;  // pack the same open BMP twice, as after a refusal
  struct Write {
    uint32_t op;
    std::vector<uint8_t> bytes;
  };
  std::vector<Write> writes;
};
using PageRun = void (*)(const PageCase&);
void runParent(const PageCase&);
void runRust(const PageCase&);

// Paint every pass in bands of a few heights, with guard bytes around each band.
template <class Paint>
void paintBands(const PageCase& c, Paint paint) {
  for (uint8_t pass = 0; pass < 3; ++pass) {
    for (const int rows : {80, 16, 7}) {
      if (rows != 80 && (pass != 1 || c.target.orientation)) continue;
      uint64_t hash = 1469598103934665603u;
      for (int first = 0; first < c.target.height; first += rows) {
        auto band = c.target;
        band.rows = std::min(rows, c.target.height - first);
        band.originY = first;
        band.strip = 1;
        band.bufferLen = band.rows * band.stride;
        std::vector<uint8_t> bytes(band.bufferLen + 32, 0xa7);
        band.buffer = bytes.data() + 16;
        paint(band, pass);
        for (const auto byte : bytes) hash = (hash ^ byte) * 1099511628211u;
      }
      trace.put(static_cast<int64_t>(hash));
    }
  }
}
