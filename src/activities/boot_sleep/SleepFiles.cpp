#include <Arduino.h>
#include <Bitmap.h>
#include <BmpToBmpConverter.h>
#include <Epub.h>
#include <Epub/converters/PngToFramebufferConverter.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>

#include <cstddef>
#include <iterator>

#include "CrossPointState.h"

extern "C" HalFile* xp_native_sleep_directory(const char* path) {
  auto dir = makeUniqueNoThrow<HalFile>(Storage.open(path));
  return dir && *dir ? dir.release() : nullptr;
}

extern "C" HalFile* xp_native_sleep_next(HalFile* dir) {
  auto entry = makeUniqueNoThrow<HalFile>(dir->openNextFile());
  return entry && *entry ? entry.release() : nullptr;
}

extern "C" bool xp_native_sleep_is_directory(const HalFile* file) { return file->isDirectory(); }

extern "C" void xp_native_sleep_name(HalFile* file, char* dest, size_t capacity) { file->getName(dest, capacity); }

extern "C" void xp_native_sleep_skip(HalFile* file, uint32_t bytes) { file->seekCur(bytes); }

extern "C" int xp_native_sleep_byte(HalFile* file) { return file->read(); }

extern "C" uint32_t xp_native_sleep_modified(HalFile* file) { return file->modificationTime(); }

extern "C" uint32_t xp_native_sleep_random(uint32_t bound) { return random(bound); }

extern "C" SleepImageCycle* xp_native_sleep_cycle(bool overlay) {
  return overlay ? &APP_STATE.overlayCycle : &APP_STATE.sleepCycle;
}

extern "C" const char* xp_native_sleep_gray_tag() { return panelGrayLevelsTag(); }

struct SleepBitmapHeader {
  int32_t width, height;
  uint16_t bpp;
  bool topDown;
  size_t rowBytes;
  bool gray;
};
// Rust reads this record as #[repr(C)] sleep_art::bmp::Header.
static_assert(offsetof(SleepBitmapHeader, width) == 0 && offsetof(SleepBitmapHeader, height) == 4 &&
              offsetof(SleepBitmapHeader, bpp) == 8 && offsetof(SleepBitmapHeader, topDown) == 10 &&
              offsetof(SleepBitmapHeader, rowBytes) == (sizeof(size_t) == 4 ? 12 : 16) &&
              offsetof(SleepBitmapHeader, gray) == offsetof(SleepBitmapHeader, rowBytes) + sizeof(size_t) &&
              sizeof(SleepBitmapHeader) == (sizeof(size_t) == 4 ? 20 : 32));

extern "C" Bitmap* xp_native_sleep_bitmap(HalFile* file, bool dither, bool thresholds, SleepBitmapHeader* header,
                                          bool* native) {
  auto bitmap = makeUniqueNoThrow<Bitmap>(*file, dither, thresholds);
  if (!bitmap || bitmap->parseHeaders() != BmpReaderError::Ok) return nullptr;
  *header = {bitmap->getWidth(),
             bitmap->getHeight(),
             bitmap->getBpp(),
             bitmap->isTopDown(),
             static_cast<size_t>(bitmap->getRowBytes()),
             bitmap->hasGreyscale()};
  *native = bitmap->hasNativePalette();
  return bitmap.release();
}

extern "C" void xp_native_sleep_bitmap_drop(Bitmap* bitmap) { delete bitmap; }
extern "C" bool xp_native_sleep_complete(const Bitmap* bitmap) { return bitmap->hasCompletePixelData(); }
extern "C" bool xp_native_sleep_seek_row(const Bitmap* bitmap, int row) { return bitmap->seekUnditheredRow(row); }
extern "C" bool xp_native_sleep_read_row(const Bitmap* bitmap, uint8_t* dest, uint8_t* scratch) {
  return bitmap->readNextRow(dest, scratch) == BmpReaderError::Ok;
}
// Rust passes sleep_art::Reason. A null path: no picture was found.
extern "C" void xp_native_sleep_left_out(const char* path, uint8_t why) {
  static constexpr const char* REASONS[] = {"not found", "damaged or unsupported file", "out of memory",
                                            "the page behind it is not available", "the panel refused it"};
  if (!path) {
    LOG_ERR("SLP", "No valid transparent sleep overlay found");
    return;
  }
  LOG_ERR("SLP", "Sleep picture %s left out: %s (free %u, largest %u)", path,
          REASONS[why < std::size(REASONS) ? why : 0], static_cast<unsigned>(ESP.getFreeHeap()),
          static_cast<unsigned>(ESP.getMaxAllocHeap()));
}
extern "C" bool xp_native_sleep_convert(HalFile* in, HalFile* out, bool crop, bool original) {
  return BmpToBmpConverter::bmpFileToBmpStream(*in, *out, crop, original);
}

extern "C" Epub* xp_native_sleep_codec(const char* path, const char* cache) {
  return makeUniqueNoThrow<Epub>(Epub::ResolvedCache{}, path, cache).release();
}
extern "C" void xp_native_sleep_codec_drop(Epub* epub) { delete epub; }

extern "C" void* xp_native_sleep_png(HalFile* file, XpPngServices* out) {
  extern GfxRenderer renderer;
  return PngToFramebufferConverter::lendOverlay(renderer, file, out);
}
