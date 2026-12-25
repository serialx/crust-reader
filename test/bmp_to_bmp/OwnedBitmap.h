#pragma once
#include <Bitmap.h>

// The whole Rust reader behind the methods of the former C++ class, for tests.
extern "C" {
void xp_test_bitmap_init(XpBitmap*, bool dithering, const uint8_t* panelLevels);
void xp_test_bitmap_drop(XpBitmap*);
uint8_t xp_test_bitmap_parse(XpBitmap*, HalFile*);
uint8_t xp_test_bitmap_dithering(XpBitmap*, HalFile*, bool enabled);
uint8_t xp_test_bitmap_gray_row(XpBitmap*, HalFile*, int32_t y, uint8_t* gray, uint8_t* row);
bool xp_test_bitmap_seek_row(XpBitmap*, HalFile*, int32_t row);
uint8_t xp_test_bitmap_rewind(XpBitmap*, HalFile*);
bool xp_test_bitmap_complete(const XpBitmap*, HalFile*);
bool xp_test_bitmap_convert(HalFile*, uint32_t width, uint32_t height, bool crop, const uint8_t* panelLevels,
                            void* context, bool (*write)(void*, const uint8_t*, size_t));
}

class OwnedBitmap : public Bitmap {
 public:
  explicit OwnedBitmap(HalFile& file, bool dithering = false, bool originalThresholds = false)
      : Bitmap(file, storage.state) {
    xp_test_bitmap_init(&state, dithering, originalThresholds ? g_panelGrayLevels : nullptr);
  }
  ~OwnedBitmap() { xp_test_bitmap_drop(&state); }
  OwnedBitmap(const OwnedBitmap&) = delete;
  OwnedBitmap& operator=(const OwnedBitmap&) = delete;
  BmpReaderError parseHeaders() { return static_cast<BmpReaderError>(xp_test_bitmap_parse(&state, &file)); }
  BmpReaderError setDithering(bool enabled) {
    return static_cast<BmpReaderError>(xp_test_bitmap_dithering(&state, &file, enabled));
  }
  BmpReaderError rewindToData() const { return static_cast<BmpReaderError>(xp_test_bitmap_rewind(&state, &file)); }
  bool seekUnditheredRow(int fileRow) const { return xp_test_bitmap_seek_row(&state, &file, fileRow); }
  // Unprocessed luminance of display-order row y (0 = top); leaves readNextRow()'s dither state alone.
  BmpReaderError readRowGray(int y, uint8_t* gray, uint8_t* rowBuffer) const {
    return static_cast<BmpReaderError>(xp_test_bitmap_gray_row(&state, &file, y, gray, rowBuffer));
  }
  bool hasCompletePixelData() const { return xp_test_bitmap_complete(&state, &file); }

 private:
  // bitmap.rs checks that a reader fits.
  union {
    XpBitmap state;
    uintptr_t words[90];
  } storage;
};
