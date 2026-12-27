#include "ScreenshotBands.h"

#include <Logging.h>
#include <Memory.h>

#include <algorithm>
#include <cstring>

#include "ScreenshotUtil.h"

XpUiRect screenshot::border(const GfxRenderer& renderer) {
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  return {static_cast<int16_t>(left + 1), static_cast<int16_t>(top + 1),
          static_cast<int16_t>(renderer.getScreenWidth() - left - right - 3),
          static_cast<int16_t>(renderer.getScreenHeight() - top - bottom - 3)};
}

#if !FREEINK_BAND_ONLY
bool ScreenshotUtil::withFeedback(void* raw, void* context, XpScreenshotFlash flash) {
  auto& renderer = static_cast<screenshot::Source*>(raw)->renderer;
  if (!renderer.storeBwBuffer()) return true;  // Saved, no feedback possible.
  const auto box = screenshot::border(renderer);
  renderer.drawRect(box.x, box.y, box.w, box.h, 2, true);
  flash(context, &renderer);
  return true;
}

void ScreenshotUtil::restore(void* raw) { static_cast<GfxRenderer*>(raw)->restoreBwBuffer(); }
#endif

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
constexpr int bandRows = 80, fileRows = 64;
}

bool screenshot::File::prepare(const Source& source) {
  const int width = residentpanel::width(), height = residentpanel::height(), stride = residentpanel::stride();
  if (height % 8 != 0) return false;
  const auto orientation = source.renderer.getOrientation();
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

bool ScreenshotUtil::paint(void* const rows, uint8_t* const strip, uint16_t first, uint16_t count) {
  return static_cast<const PresentationRows*>(rows)->paintRows(strip, first, count);
}
#else
bool ScreenshotUtil::paint(void*, uint8_t*, uint16_t, uint16_t) { return false; }
#endif
