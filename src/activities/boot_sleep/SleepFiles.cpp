#include <Arduino.h>
#include <BitmapHelpers.h>
#include <Epub.h>
#include <Epub/converters/PngToFramebufferConverter.h>
#include <HalDisplay.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>

#include <iterator>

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

extern "C" uint32_t xp_native_sleep_modified(HalFile* file) { return file->modificationTime(); }

extern "C" uint32_t xp_native_sleep_random(uint32_t bound) { return random(bound); }

extern "C" const char* xp_native_sleep_gray_tag() { return panelGrayLevelsTag(); }

// Rust passes sleep_art::Reason. A null path: no picture was found.
extern "C" void xp_native_sleep_left_out(const char* path, uint8_t why) {
  static constexpr const char* REASONS[] = {"not found",
                                            "damaged or unsupported file",
                                            "out of memory",
                                            "the page behind it is not available",
                                            "the panel refused it",
                                            "could not write the overlay cache",
                                            "could not read the overlay cache",
                                            "cached for next sleep (out of memory)"};
  if (!path) {
    LOG_ERR("SLP", "No valid transparent sleep overlay found");
    return;
  }
  LOG_ERR("SLP", "Sleep picture %s left out: %s (free %u, largest %u)", path,
          REASONS[why < std::size(REASONS) ? why : 0], static_cast<unsigned>(ESP.getFreeHeap()),
          static_cast<unsigned>(ESP.getMaxAllocHeap()));
}
extern "C" void xp_native_sleep_panel(uint16_t* width, uint16_t* height) {
  *width = display.getDisplayWidth();
  *height = display.getDisplayHeight();
}

extern "C" Epub* xp_native_sleep_codec(const char* path, const char* cache) {
  return makeUniqueNoThrow<Epub>(Epub::ResolvedCache{}, path, cache).release();
}
extern "C" void xp_native_sleep_codec_drop(Epub* epub) { delete epub; }

extern "C" void* xp_native_sleep_png(HalFile* file, XpPngServices* out) {
  extern GfxRenderer renderer;
  return PngToFramebufferConverter::lendOverlay(renderer, file, out);
}
