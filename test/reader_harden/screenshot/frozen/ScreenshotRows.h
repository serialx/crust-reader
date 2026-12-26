#pragma once

#include <cstdint>
#include <cstring>

namespace screenshot {
// Transpose each panel byte with its seven neighbours. Inverted portrait
// reverses both the order of file rows and the direction along each row.
inline void portrait(const uint8_t* strip, int stride, int rows, int outEnd, int lastX, int count, uint8_t* rotated,
                     int fileStride, bool inverted) {
  const int firstByte = (lastX - count + 1) / 8, lastByte = lastX / 8;
  for (int y = 0; y < rows; y += 8) {
    // Rows y..y+7 fill bits 0..7 of one file byte.
    const int outByte = inverted ? (outEnd + y) / 8 : (outEnd - 8 - y) / 8;
    for (int b = firstByte; b <= lastByte; ++b) {
      uint64_t x = 0;
      for (int k = 0; k < 8; ++k) x = x << 8 | strip[(y + (inverted ? k : 7 - k)) * stride + b];
      uint64_t t = (x ^ (x >> 7)) & 0x00AA00AA00AA00AAULL;
      x ^= t ^ (t << 7);
      t = (x ^ (x >> 14)) & 0x0000CCCC0000CCCCULL;
      x ^= t ^ (t << 14);
      t = (x ^ (x >> 28)) & 0x00000000F0F0F0F0ULL;
      x ^= t ^ (t << 28);
      for (int j = 0; j < 8; ++j) {
        const int r = inverted ? b * 8 + j - (lastX - count + 1) : lastX - (b * 8 + j);
        if (r >= 0 && r < count) rotated[r * fileStride + outByte] = static_cast<uint8_t>(x >> (56 - 8 * j));
      }
    }
  }
}

inline void landscape(const uint8_t* strip, int stride, int count, uint8_t* rotated, int fileStride, bool cw) {
  for (int r = 0; r < count; ++r) {
    auto* dst = rotated + r * fileStride;
    const auto* src = strip + (cw ? r : count - 1 - r) * stride;
    if (cw) {
      for (int b = 0; b < stride; ++b) {
        uint8_t v = src[stride - 1 - b];
        v = (v >> 4) | (v << 4);
        v = ((v & 0xcc) >> 2) | ((v & 0x33) << 2);
        dst[b] = ((v & 0xaa) >> 1) | ((v & 0x55) << 1);
      }
    } else {
      memcpy(dst, src, stride);
    }
  }
}
}  // namespace screenshot
