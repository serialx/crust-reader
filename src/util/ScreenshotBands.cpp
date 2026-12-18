#include "ScreenshotBands.h"

#include <Logging.h>
#include <Memory.h>

#include <algorithm>
#include <cstring>

#include "ScreenshotRows.h"
#include "ScreenshotUtil.h"
#include "components/ResidentImageFrame.h"

namespace {
struct Feedback {
  GfxRenderer& renderer;
  int left, top, width, height;
  void draw() const { renderer.drawRect(left, top, width, height, 2, true); }

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  PresentationRows* rows = nullptr;
  ResidentImageFrame* frame = nullptr;
  bool border = true;

  static bool paint(void* raw, const XpGlyphTarget& band, uint8_t) {
    auto& self = *static_cast<Feedback*>(raw);
    if (!self.rows->paintRows(band.buffer, band.originY, band.rows)) return false;
    if (self.border) {
      self.renderer.beginStripTarget(band.buffer, band.originY, band.rows);
      self.draw();
      self.renderer.endStripTarget();
    }
    return true;
  }
#endif
};
}  // namespace

bool ScreenshotUtil::withFeedback(void* raw, void* context, XpScreenshotFlash flash) {
  auto& source = *static_cast<screenshot::Source*>(raw);
  LOG_DBG("SCR", "Screenshot saved to %s", source.filename);
  auto& renderer = source.renderer;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!source.rows)
#endif
  {
    if (!renderer.storeBwBuffer()) return true;  // Saved, no feedback possible.
  }
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  Feedback feedback{renderer, left + 1, top + 1, renderer.getScreenWidth() - left - right - 3,
                    renderer.getScreenHeight() - top - bottom - 3};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (source.rows) {
    feedback.rows = source.rows;
    ResidentImageFrame frame(renderer, Feedback::paint, &feedback);
    feedback.frame = &frame;
    if (!frame.prepare(display.isInverted()) || !frame.installPrepared(true)) return false;
    flash(context, &feedback);
    renderer.publishPresentation(source.presentation);
    LOG_INF("FBF", "Screenshot feedback bands=%u", frame.bands());
    return true;
  }
#endif
  feedback.draw();
  flash(context, &feedback);
  return true;
}

void ScreenshotUtil::restore(void* raw) {
  auto& feedback = *static_cast<Feedback*>(raw);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (feedback.frame) {
    feedback.border = false;
    feedback.frame->repaintFirstBand();
    display.cleanupGrayscaleBuffers(nullptr);
    return;
  }
#endif
  feedback.renderer.restoreBwBuffer();
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
constexpr int bandRows = 80, fileRows = 64;
}

bool screenshot::File::prepare(const Source& source) {
  const int width = residentpanel::width(), height = residentpanel::height(), stride = residentpanel::stride();
  if (height % 8 != 0) return false;
  rows = source.rows;
  orientation = source.renderer.getOrientation();
  const bool portrait = orientation == GfxRenderer::Portrait || orientation == GfxRenderer::PortraitInverted;
  const int fileStride = ((portrait ? height : width) + 31) / 32 * 4;
  strip = makeUniqueNoThrow<uint8_t[]>(bandRows * stride);
  // A quarter-screen chunk needs four portrait passes. Retry with 64 rows on a tight heap.
  chunkRows = portrait ? (width + 3) / 4 : bandRows;
  rotated = makeUniqueNoThrow<uint8_t[]>(chunkRows * fileStride);
  if (!rotated) {
    chunkRows = fileRows;
    rotated = makeUniqueNoThrow<uint8_t[]>(chunkRows * fileStride);
  }
  return strip && rotated;
}
#endif

const uint8_t* ScreenshotUtil::chunk(const void* raw, uint16_t firstFile, uint16_t count) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  const auto& file = *static_cast<const screenshot::File*>(raw);
  const int width = residentpanel::width(), height = residentpanel::height(), stride = residentpanel::stride();
  const bool inverted = file.orientation == GfxRenderer::PortraitInverted;
  const bool portrait = inverted || file.orientation == GfxRenderer::Portrait;
  if (!file.rows || !count || count > file.chunkRows || firstFile + count > (portrait ? width : height)) return nullptr;
  const int fileStride = ((portrait ? height : width) + 31) / 32 * 4;
  auto* strip = file.strip.get();
  auto* rotated = file.rotated.get();
  memset(rotated, 0, count * fileStride);
  if (!portrait) {
    const bool cw = file.orientation == GfxRenderer::LandscapeClockwise;
    if (!file.rows->paintRows(strip, cw ? firstFile : height - firstFile - count, count)) return nullptr;
    screenshot::landscape(strip, stride, count, rotated, fileStride, cw);
  } else {
    for (int first = 0; first < height; first += bandRows) {
      const int rows = std::min(bandRows, height - first);
      if (!file.rows->paintRows(strip, first, rows)) return nullptr;
      screenshot::portrait(strip, stride, rows, inverted ? first : height - first,
                           inverted ? firstFile + count - 1 : width - 1 - firstFile, count, rotated, fileStride,
                           inverted);
    }
  }
  return rotated;
#else
  return nullptr;
#endif
}
