#pragma once

#include <HalStorage.h>

#include <cstdint>

#include "BitmapHelpers.h"
#include "xp_bitmap.h"

#pragma pack(push, 1)
struct BmpHeader {
  struct {
    uint16_t bfType;
    uint32_t bfSize;
    uint16_t bfReserved1;
    uint16_t bfReserved2;
    uint32_t bfOffBits;
  } fileHeader;
  struct {
    uint32_t biSize;
    int32_t biWidth;
    int32_t biHeight;
    uint16_t biPlanes;
    uint16_t biBitCount;
    uint32_t biCompression;
    uint32_t biSizeImage;
    int32_t biXPelsPerMeter;
    int32_t biYPelsPerMeter;
    uint32_t biClrUsed;
    uint32_t biClrImportant;
  } infoHeader;
  struct RgbQuad {
    uint8_t rgbBlue;
    uint8_t rgbGreen;
    uint8_t rgbRed;
    uint8_t rgbReserved;
  };
  RgbQuad colors[2];
};
#pragma pack(pop)

enum class BmpReaderError : uint8_t {
  Ok = 0,
  FileInvalid,
  SeekStartFailed,

  NotBMP,
  DIBTooSmall,

  BadPlanes,
  UnsupportedBpp,
  UnsupportedCompression,

  BadDimensions,
  ImageTooLarge,
  PaletteTooLarge,

  SeekPixelDataFailed,
  BufferTooSmall,
  OomRowBuffer,
  ShortReadRow,
  OomDitherer,
};

// A Rust screen opens and parses the file (xp-ffi/src/bitmap.rs) and lends both
// parts to GfxRenderer::drawBitmap() on boards with a full frame buffer.
class Bitmap {
 public:
  Bitmap(HalFile& file, XpBitmap& state) : file(file), state(state) {}
  // Packed 2bpp output, 0 = black, 1 = dark gray, 2 = light gray, 3 = white. rowBuffer holds getRowBytes().
  BmpReaderError readNextRow(uint8_t* data, uint8_t* rowBuffer) const {
    return static_cast<BmpReaderError>(xp_bitmap_next_row(&state, &file, data, rowBuffer));
  }
  int getWidth() const { return state.width; }
  int getHeight() const { return state.height; }
  bool isTopDown() const { return state.topDown; }
  bool hasGreyscale() const { return state.bpp > 1; }
  int getRowBytes() const { return state.rowBytes; }
  uint16_t getBpp() const { return state.bpp; }
  bool hasNativePalette() const { return state.native; }
  bool is1Bit() const { return state.bpp == 1; }

 protected:
  HalFile& file;
  XpBitmap& state;
};
