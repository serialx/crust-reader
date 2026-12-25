#pragma once
#include <stdint.h>

class HalFile;

// The first fields of a parsed Rust BMP reader (xp-core/src/image/bmp.rs).
// Rust owns the record; C++ only borrows it.
struct XpBitmap {
  int32_t width, height, rowBytes;
  uint16_t bpp;
  bool topDown, native;
};

// Zero is success, else a BmpReaderError. packed holds (width + 3) / 4 bytes and row holds rowBytes.
extern "C" uint8_t xp_bitmap_next_row(XpBitmap*, HalFile*, uint8_t* packed, uint8_t* row);
