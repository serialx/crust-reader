#include "PngToBmpConverter.h"

#include <BuildScratch.h>
#include <HalDisplay.h>
#include <Logging.h>
#include <Memory.h>
#include <PngDiagnostics.h>
#include <freertos/FreeRTOS.h>
#include <freertos/task.h>
#include <xp_ffi.h>
#include <xp_source_cover.h>

#include "../GfxRenderer/BitmapHelpers.h"

namespace {
struct Context {
  HalFile& input;
  Print& output;
  int width, height;
  bool* outOfMemory;
};
size_t read(void* context, uint32_t offset, uint8_t* bytes, size_t length) {
  auto& file = static_cast<Context*>(context)->input;
  if (file.position() != offset && !file.seek(offset)) return 0;
  const int count = file.read(bytes, length);
  return count > 0 ? static_cast<size_t>(count) : 0;
}
bool write(void* context, uint32_t, const uint8_t* bytes, size_t length) {
  return static_cast<Context*>(context)->output.write(bytes, length) == length;
}
void progress(void*) { vTaskDelay(1); }
void diagnostic(void* raw, uint32_t event, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
  const auto& self = *static_cast<Context*>(raw);
  switch (event) {
    case XP_PNG_DIAG_Scanline:
    case XP_PNG_DIAG_Inflate:
    case XP_PNG_DIAG_RowScratch:
    case XP_PNG_DIAG_Atkinson1:
    case XP_PNG_DIAG_Atkinson2:
    case XP_PNG_DIAG_Accumulators:
      if (self.outOfMemory) *self.outOfMemory = true;
      break;
  }
  logPngDiagnostic(event, a, b, c, d, self.width, self.height);
}
struct PngLoan {
  Context context;
  XpPngServices services;
  XpPngBmpConfig config;
  std::unique_ptr<uint8_t[]> owned;
  uint8_t* scratch;
};
static_assert(sizeof(PngLoan) <= sourcecover::CODEC_BYTES && alignof(PngLoan) <= alignof(uint64_t));
bool openPng(void* storage, HalFile& pngFile, Print& bmpOut, int targetWidth, int targetHeight, bool oneBit, bool crop,
             bool originalThresholds, bool* outOfMemory, size_t scratchBytes) {
  LOG_DBG("PNG", "Converting PNG to %s BMP (target: %dx%d)", oneBit ? "1-bit" : "2-bit", targetWidth, targetHeight);
  if (pngFile.size() > UINT32_MAX) return false;
  auto* loan =
      new (storage) PngLoan{{pngFile, bmpOut, targetWidth, targetHeight, outOfMemory},
                            {},
                            {targetWidth,
                             targetHeight,
                             oneBit,
                             crop,
                             originalThresholds,
                             {g_panelGrayLevels[0], g_panelGrayLevels[1], g_panelGrayLevels[2], g_panelGrayLevels[3]}},
                            nullptr,
                            nullptr};
  loan->services = {&loan->context, read, nullptr, write, progress, static_cast<uint32_t>(pngFile.size()), diagnostic};
  if (buildscratch::preferOwned()) {
    loan->owned = makeUniqueNoThrow<uint8_t[]>(scratchBytes);
    loan->scratch = loan->owned.get();
  } else {
    loan->scratch = buildscratch::claim(scratchBytes);
  }
  return true;
}
}  // namespace

bool sourcecover::png(void* storage, XpCoverCodec& codec, HalFile& file, Print& output, const Target& target, bool* oom,
                      size_t size) {
  if (!openPng(storage, file, output, target.width, target.height, target.oneBit, target.crop, target.original, oom,
               size))
    return false;
  auto& loan = *static_cast<PngLoan*>(storage);
  codec.input = &loan.services;
  codec.config = &loan.config;
  codec.scratch = loan.scratch;
  codec.length = loan.scratch ? size : 0;
  return true;
}

void sourcecover::closePng(void* storage) {
  auto& loan = *static_cast<PngLoan*>(storage);
  buildscratch::release(loan.owned ? nullptr : loan.scratch);
  loan.~PngLoan();
}

bool PngToBmpConverter::pngFileToBmpStreamInternal(HalFile& pngFile, Print& bmpOut, int targetWidth, int targetHeight,
                                                   bool oneBit, bool crop, bool originalThresholds, bool* outOfMemory) {
  alignas(PngLoan) uint8_t storage[sizeof(PngLoan)];
  const size_t scratchBytes = xp_png_scratch_size();
  if (!openPng(storage, pngFile, bmpOut, targetWidth, targetHeight, oneBit, crop, originalThresholds, outOfMemory,
               scratchBytes))
    return false;
  auto& loan = *reinterpret_cast<PngLoan*>(storage);
  const bool ok = xp_png_bmp(&loan.services, &loan.config, loan.scratch, loan.scratch ? scratchBytes : 0);
  sourcecover::closePng(&loan);
  return ok;
}

bool PngToBmpConverter::pngFileToBmpStream(HalFile& pngFile, Print& bmpOut, bool crop, bool originalThresholds) {
  return pngFileToBmpStreamInternal(pngFile, bmpOut, display.getDisplayHeight(), display.getDisplayWidth(), false, crop,
                                    originalThresholds);
}

#ifndef ARDUINO
bool PngToBmpConverter::pngFileToBmpStreamWithSize(HalFile& pngFile, Print& bmpOut, int targetMaxWidth,
                                                   int targetMaxHeight) {
  return pngFileToBmpStreamInternal(pngFile, bmpOut, targetMaxWidth, targetMaxHeight, false);
}
#endif

bool PngToBmpConverter::pngFileTo1BitBmpStreamWithSize(HalFile& pngFile, Print& bmpOut, int targetMaxWidth,
                                                       int targetMaxHeight, bool* outOfMemory) {
  return pngFileToBmpStreamInternal(pngFile, bmpOut, targetMaxWidth, targetMaxHeight, true, true, false, outOfMemory);
}
