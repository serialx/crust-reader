#include "ScreenshotBands.h"

#include <Logging.h>
#include <Memory.h>

#include <algorithm>
#include <cstring>

#include "ScreenshotRows.h"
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
    // Rows may accept only whole bands, and a chunk can lie across two. Keep the last band for the next chunk.
    for (int done = 0; done < count;) {
      const int y = cw ? firstFile + done : height - 1 - firstFile - done;
      const int first = y / bandRows * bandRows, rows = std::min(bandRows, height - first);
      if (first != file.stripFirst) {
        file.stripFirst = -1;
        if (!file.rows->paintRows(strip, first, rows)) return nullptr;
        file.stripFirst = first;
      }
      const int copied = std::min(count - done, cw ? first + rows - y : y - first + 1);
      screenshot::landscape(strip + (cw ? y - first : y - first + 1 - copied) * stride, stride, copied,
                            rotated + done * fileStride, fileStride, cw);
      done += copied;
    }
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
