#include "Bitmap.h"

#include <Logging.h>

#include <iterator>
#include <memory>
#include <new>

// File calls of the Rust BMP reader. Rust lends the slot of an OpenBitmap;
// every other handle belongs to its caller.
static_assert(sizeof(HalFile) <= (sizeof(uintptr_t) == 4 ? 3 : 40) * sizeof(uintptr_t) &&
              alignof(HalFile) <= alignof(uintptr_t));

extern "C" {
// False leaves nothing to close.
bool xp_native_bitmap_open(HalFile* slot, const char* module, const char* path) {
  new (slot) HalFile();
  if (Storage.openFileForRead(module, path, *slot)) return true;
  std::destroy_at(slot);
  return false;
}
void xp_native_bitmap_close(HalFile* slot) { std::destroy_at(slot); }
bool xp_native_bitmap_is_open(const HalFile* file) { return file->isOpen(); }
bool xp_native_bitmap_seek(HalFile* file, uint64_t at) { return file->seek64(at); }
void xp_native_bitmap_skip(HalFile* file, uint32_t bytes) { file->seekCur(bytes); }
int xp_native_bitmap_byte(HalFile* file) { return file->read(); }
int xp_native_bitmap_read(HalFile* file, uint8_t* dest, size_t bytes) { return file->read(dest, bytes); }
size_t xp_native_bitmap_write(HalFile* file, const uint8_t* bytes, size_t count) {
  return file->HalFile::write(bytes, count);
}
uint64_t xp_native_bitmap_size(HalFile* file) { return file->fileSize64(); }
const uint8_t* xp_native_bitmap_levels() { return g_panelGrayLevels; }
// The number is the BmpReaderError of the source.
static const char* errorName(uint32_t error) {
  static constexpr const char* NAMES[] = {
      "Ok",
      "FileInvalid",
      "SeekStartFailed",
      "NotBMP (missing 'BM')",
      "DIBTooSmall (<40 bytes)",
      "BadPlanes (!= 1)",
      "UnsupportedBpp (expected 1, 2, 4, 8, 24, or 32)",
      "UnsupportedCompression (expected BI_RGB or BI_BITFIELDS for 32bpp)",
      "BadDimensions",
      "ImageTooLarge (max 2048x3072)",
      "PaletteTooLarge",
      "SeekPixelDataFailed",
      "BufferTooSmall",
      "OomRowBuffer",
      "ShortReadRow",
      "OomDitherer",
  };
  return error < std::size(NAMES) ? NAMES[error] : "Unknown";
}
// The events are Log in xp-core/src/image/bmp.rs.
void xp_native_bitmap_log(uint8_t event, uint32_t value) {
  const auto number = static_cast<unsigned>(value);
  switch (event) {
    case 0:
      LOG_ERR("BMP", "OOM: row window (%u bytes), falling back to per-row reads", number);
      break;
    case 1:
      LOG_ERR("BMP", "OOM: Atkinson ditherer or row buffers");
      break;
    case 2:
      LOG_ERR("BMP", "Invalid source BMP: %s", errorName(value));
      break;
    case 3:
      LOG_ERR("BMP", "OOM: BMP conversion buffers (%u bytes)", number);
      break;
    case 4:
      LOG_ERR("BMP", "OOM: BMP conversion ditherer (width %u)", number);
      break;
    case 5:
      LOG_ERR("BMP", "Failed to write BMP header");
      break;
    case 6:
      LOG_ERR("BMP", "Failed to read source row %u", number);
      break;
    case 7:
      LOG_ERR("BMP", "Short BMP row write");
      break;
    // Viewer cover failures in app/viewer/device/publication.rs.
    case 8:
      LOG_ERR("BMP", "Failed to remove previous sleep image pixels");
      break;
    case 9:
      LOG_ERR("BMP", "Invalid sleep image pixels");
      break;
    case 10:
      LOG_ERR("BMP", "Incomplete sleep image pixels");
      break;
    case 11:
      LOG_ERR("BMP", "OOM: sleep image row");
      break;
    case 12:
      LOG_ERR("BMP", "Failed to write sleep image header");
      break;
    case 13:
      LOG_ERR("BMP", "Failed to write sleep image row %d", static_cast<int>(value));
      break;
    case 14:
      LOG_ERR("BMP", "Failed to close sleep image");
      break;
    case 15:
      LOG_ERR("BMP", "Failed to publish sleep image");
      break;
    case 16:
      LOG_ERR("BMP", "OOM: sleep cover copy buffer");
      break;
  }
}
}
