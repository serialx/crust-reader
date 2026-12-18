#include "JpegToBmpConverter.h"

#include <Arduino.h>
#include <HalDisplay.h>
#include <HalStorage.h>
#include <JPEGDEC.h>
#include <Logging.h>
#include <Memory.h>
#include <freertos/FreeRTOS.h>
#include <freertos/task.h>
#include <xp_ffi.h>
#include <xp_source_cover.h>

#include "../GfxRenderer/BitmapHelpers.h"
namespace {
constexpr size_t MIN_FREE_HEAP = 52 * 1024;
// Static file pointer for JPEGDEC open callback.
// Safe in single-threaded embedded context; never accessed concurrently.
static HalFile* s_jpegFile = nullptr;
static uint32_t s_lastYieldMs = 0;

// Let other tasks run once 250 ms have passed, the page decoder's cadence.
static void yieldToIdle() {
  const uint32_t now = millis();
  if (now - s_lastYieldMs < 250) return;
  s_lastYieldMs = now;
  vTaskDelay(1);
}

static void yieldDuringJpegIo() { yieldToIdle(); }

void* bmpJpegOpen(const char* /*filename*/, int32_t* size) {
  if (!s_jpegFile || !*s_jpegFile) return nullptr;
  s_jpegFile->seek(0);
  *size = static_cast<int32_t>(s_jpegFile->size());
  yieldDuringJpegIo();
  return s_jpegFile;
}

void bmpJpegClose(void* /*handle*/) {
  // Caller owns the file — do not close it here
}

int32_t bmpJpegRead(JPEGFILE* pFile, uint8_t* pBuf, int32_t len) {
  auto* f = reinterpret_cast<HalFile*>(pFile->fHandle);
  if (!f) return 0;
  int32_t n = f->read(pBuf, len);
  if (n < 0) n = 0;
  pFile->iPos += n;
  yieldDuringJpegIo();
  return n;
}

int32_t bmpJpegSeek(JPEGFILE* pFile, int32_t pos) {
  auto* f = reinterpret_cast<HalFile*>(pFile->fHandle);
  if (!f || !f->seek(pos)) return -1;
  pFile->iPos = pos;
  yieldDuringJpegIo();
  return pos;
}

enum class JpegDiagnostic : uint32_t {
  Dimensions = 0,
  ProgressiveGrid = 1,
  InvalidDimensions = 2,
  Scaling = 3,
  McuAllocation = 4,
  RowAllocation = 5,
  SmoothAllocation = 6,
  Smoothing = 7,
  ScaleAllocation = 8,
  DitherOneAllocation = 9,
  DitherTwoAllocation = 10,
  BlockOrigin = 11,
  MissingRows = 12
};
struct Context {
  JPEGDEC& jpeg;
  Print& output;
  int sourceWidth, sourceHeight, targetWidth, targetHeight;
  void* state = nullptr;
  XpAssetJpegBlock block = nullptr;
  bool attempted = false;
  int result = 0;
  bool outOfMemory = false;
};
int draw(JPEGDRAW* row) {
  auto& self = *static_cast<Context*>(row->pUser);
  return self.block(self.state, row->x, row->y, row->iWidthUsed, row->iHeight, row->iWidth,
                    reinterpret_cast<const uint8_t*>(row->pPixels));
}
bool write(void* raw, const uint8_t* bytes, size_t len) {
  return static_cast<Context*>(raw)->output.write(bytes, len) == len;
}
void progress(void*) { yieldToIdle(); }
bool decode(void* raw, void* state, XpAssetJpegBlock block) {
  auto& self = *static_cast<Context*>(raw);
  self.state = state;
  self.block = block;
  self.attempted = true;
  self.jpeg.setPixelType(EIGHT_BIT_GRAYSCALE);
  self.jpeg.setUserPointer(&self);
  self.result = self.jpeg.decode(0, 0, 0);
  return self.result == 1;
}
// Events describe conversion milestones and failures; formatting stays in C++.
void diagnostic(void* raw, uint32_t event, [[maybe_unused]] int32_t a, [[maybe_unused]] int32_t b,
                [[maybe_unused]] int32_t c, [[maybe_unused]] int32_t d) {
  auto& self = *static_cast<Context*>(raw);
  switch (static_cast<JpegDiagnostic>(event)) {
    case JpegDiagnostic::Dimensions:
      LOG_DBG("JPG", "JPEG dimensions: %dx%d", a, b);
      break;
    case JpegDiagnostic::ProgressiveGrid:
      LOG_DBG("JPG", "Progressive JPEG decode uses 1/8 source: %dx%d", a, b);
      break;
    case JpegDiagnostic::InvalidDimensions:
      LOG_DBG("JPG", "Image too large or invalid (%dx%d), max supported: %dx%d", a, b, 2048, 3072);
      break;
    case JpegDiagnostic::Scaling:
      LOG_DBG("JPG", "Scaling source %dx%d (decode grid %dx%d) -> %dx%d (target %dx%d)", self.sourceWidth,
              self.sourceHeight, a, b, c, d, self.targetWidth, self.targetHeight);
      break;
    case JpegDiagnostic::McuAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: MCU buffer (%d bytes)", a);
      break;
    case JpegDiagnostic::RowAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: BMP row buffer");
      break;
    case JpegDiagnostic::SmoothAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: progressive smoothing buffers");
      break;
    case JpegDiagnostic::Smoothing:
      LOG_DBG("JPG", "Progressive smoothing: %dx%d -> %dx%d, buffers=%u bytes", a, b, c, d,
              static_cast<unsigned>(c * 3));
      break;
    case JpegDiagnostic::ScaleAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: scaling buffers");
      break;
    case JpegDiagnostic::DitherOneAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: Atkinson1BitDitherer");
      break;
    case JpegDiagnostic::DitherTwoAllocation:
      self.outOfMemory = true;
      LOG_ERR("JPG", "OOM: AtkinsonDitherer");
      break;
    case JpegDiagnostic::BlockOrigin:
      LOG_ERR("JPG", "Unexpected JPEG block origin (%d,%d) for decode grid %dx%d", a, b, c, d);
      break;
    case JpegDiagnostic::MissingRows:
      LOG_ERR("JPG", "No progressive rows decoded for smoothing");
      break;
  }
}
struct JpegLoan {
  std::unique_ptr<JPEGDEC> decoder;
  Context context;
  XpAssetJpegServices services;
  XpAssetJpegConfig config;
  bool* oom;
};
static_assert(sizeof(JpegLoan) <= sourcecover::CODEC_BYTES && alignof(JpegLoan) <= alignof(uint64_t));

bool openJpeg(void* storage, HalFile& file, Print& output, int width, int height, bool oneBit, bool crop,
              bool originalThresholds, bool* outOfMemory) {
  LOG_DBG("JPG", "Converting JPEG to %s BMP (target: %dx%d)", oneBit ? "1-bit" : "2-bit", width, height);
  if (ESP.getFreeHeap() < MIN_FREE_HEAP) {
    if (outOfMemory) *outOfMemory = true;
    LOG_ERR("JPG", "Not enough heap for JPEG decoder (%u free, need %u)", ESP.getFreeHeap(), MIN_FREE_HEAP);
    return false;
  }
  s_jpegFile = &file;
  auto jpeg = makeUniqueNoThrow<JPEGDEC>();
  if (!jpeg) {
    if (outOfMemory) *outOfMemory = true;
    LOG_ERR("JPG", "OOM: JPEG decoder");
    return false;
  }
  if (jpeg->open("", bmpJpegOpen, bmpJpegClose, bmpJpegRead, bmpJpegSeek, draw) != 1) {
    LOG_ERR("JPG", "JPEG open failed (err=%d)", jpeg->getLastError());
    return false;
  }
  auto* decoder = jpeg.get();
  auto* loan =
      new (storage) JpegLoan{std::move(jpeg),
                             {*decoder, output, decoder->getWidth(), decoder->getHeight(), width, height},
                             {},
                             {width,
                              height,
                              oneBit,
                              crop,
                              originalThresholds,
                              {g_panelGrayLevels[0], g_panelGrayLevels[1], g_panelGrayLevels[2], g_panelGrayLevels[3]}},
                             outOfMemory};
  loan->services = {&loan->context, write, progress, diagnostic, decode};
  return true;
}
}  // namespace

bool sourcecover::jpeg(void* storage, XpCoverCodec& codec, HalFile& file, Print& output, const Target& target,
                       bool* oom) {
  if (!openJpeg(storage, file, output, target.width, target.height, target.oneBit, target.crop, target.original, oom))
    return false;
  auto& loan = *static_cast<JpegLoan*>(storage);
  codec.input = &loan.services;
  codec.config = &loan.config;
  codec.width = loan.context.sourceWidth;
  codec.height = loan.context.sourceHeight;
  codec.progressive = loan.decoder->getJPEGType() == JPEG_MODE_PROGRESSIVE;
  return true;
}

void sourcecover::closeJpeg(void* storage, bool success) {
  auto& loan = *static_cast<JpegLoan*>(storage);
  const auto& context = loan.context;
  if (!success) {
    if (loan.oom) *loan.oom = context.outOfMemory;
    if (context.attempted)
      LOG_ERR("JPG", "JPEG decode failed (rc=%d, err=%d)", context.result, loan.decoder->getLastError());
  } else {
    LOG_DBG("JPG", "Successfully converted JPEG to BMP");
  }
  loan.decoder->close();
  loan.~JpegLoan();
}

bool JpegToBmpConverter::jpegFileToBmpStreamInternal(HalFile& file, Print& output, int width, int height, bool oneBit,
                                                     bool crop, bool originalThresholds, bool* outOfMemory) {
  alignas(JpegLoan) uint8_t storage[sizeof(JpegLoan)];
  if (!openJpeg(storage, file, output, width, height, oneBit, crop, originalThresholds, outOfMemory)) return false;
  auto& loan = *reinterpret_cast<JpegLoan*>(storage);
  const bool ok =
      xp_assets_jpeg_bmp(loan.context.sourceWidth, loan.context.sourceHeight,
                         loan.decoder->getJPEGType() == JPEG_MODE_PROGRESSIVE, &loan.config, &loan.services);
  sourcecover::closeJpeg(&loan, ok);
  return ok;
}
// Core function: Convert JPEG file to 2-bit BMP (uses default target size)
bool JpegToBmpConverter::jpegFileToBmpStream(HalFile& jpegFile, Print& bmpOut, bool crop, bool originalThresholds) {
  // Use runtime display dimensions (swapped for portrait cover sizing)
  const int targetWidth = display.getDisplayHeight();
  const int targetHeight = display.getDisplayWidth();
  return jpegFileToBmpStreamInternal(jpegFile, bmpOut, targetWidth, targetHeight, false, crop, originalThresholds);
}

#ifndef ARDUINO
// Convert with custom target size (for thumbnails, 2-bit)
bool JpegToBmpConverter::jpegFileToBmpStreamWithSize(HalFile& jpegFile, Print& bmpOut, int targetMaxWidth,
                                                     int targetMaxHeight) {
  return jpegFileToBmpStreamInternal(jpegFile, bmpOut, targetMaxWidth, targetMaxHeight, false);
}
#endif

// Convert to 1-bit BMP (black and white only, no grays) for fast home screen rendering
bool JpegToBmpConverter::jpegFileTo1BitBmpStreamWithSize(HalFile& jpegFile, Print& bmpOut, int targetMaxWidth,
                                                         int targetMaxHeight, bool* outOfMemory) {
  return jpegFileToBmpStreamInternal(jpegFile, bmpOut, targetMaxWidth, targetMaxHeight, true, true, false, outOfMemory);
}
