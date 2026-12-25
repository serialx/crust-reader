#include "ImagePackedWriter.h"

#if CROSSPOINT_ACCELERATED_IMAGES
#include <Logging.h>
#include <Memory.h>

#include <cstring>

#include "ImagePackedBand.h"

#if defined(ARDUINO) || defined(XP_IMAGE_KERNEL_TEST)
#include <xp_ffi.h>

// The Rust pipeline lends validated portrait spans. No pointer survives the call.
extern "C" void xp_image_dither_span(uint8_t* gray, size_t count, int x, int y) {
  imageops::ditherBayer4LevelSpan(gray, gray, count, x, y);
}

extern "C" void xp_image_rgb_span(const uint8_t* rgb, uint8_t* gray, size_t count) {
  imageops::rgb24ToGraySpan(rgb, gray, count);
}

extern "C" void xp_image_bgr_span(const uint8_t* bgr, uint8_t* gray, size_t count) {
  imageops::bgr24ToGraySpan(bgr, gray, count);
}

extern "C" void xp_image_index_span(const uint8_t* packed, uint8_t* indices, size_t count, uint8_t bits) {
  imageops::unpackIndexSpan(packed, indices, count, static_cast<imageops::IndexDepth>(bits));
}

extern "C" void xp_image_level_band(const XpImageTarget* target, int x, int byte, int width, const uint8_t* rows,
                                    uint8_t valid) {
  const int step = target->orientation == 0 ? -target->stride : target->stride;
  const int y = (target->orientation == 0 ? target->height - 1 - x : x) - target->origin;
  auto* first = target->data + y * target->stride + byte;
  for (int column = 0; column < width; column += 8) {
    alignas(16) uint8_t tile[64]{};
    alignas(16) uint8_t planes[16];
    const int count = std::min(8, width - column);
    for (int lane = 0; lane < 8; ++lane) {
      memcpy(tile + lane * 8, rows + lane * width + column, count);
    }
    imageops::levelTile8x8ToPlanes(tile, planes);
    for (int c = 0; c < count; ++c) {
      imagePlane::merge(first[(column + c) * step], planes[c], planes[8 + c], valid,
                        static_cast<glyphBitmap::Plane>(target->mode), target->absolute != 0);
    }
  }
}

extern "C" void xp_image_packed_band(const XpImageTarget* target, int x, int byte, int width,
                                     const uint8_t* const* rows) {
  const int y = (target->orientation == 0 ? target->height - 1 - x : x) - target->origin;
  const int step = target->orientation == 0 ? -target->stride : target->stride;
  imagePacked::drawBand(rows, {width, 0, width},
                        {target->data + y * target->stride + byte, step, static_cast<glyphBitmap::Plane>(target->mode),
                         target->absolute != 0},
                        imagePacked::WhitePixels::Draw);
}
#endif

namespace imagePacked {
Writer::Writer(const glyphBitmap::Target& target, int width, int first, int end, int top, int bottom,
               glyphBitmap::Plane plane, bool absolute, bool whiteAsTransparent, bool enabled)
    : target(target),
      width(width),
      first(first),
      end(end),
      top(top),
      bottom(bottom),
      plane(plane),
      absolute(absolute),
      whiteAsTransparent(whiteAsTransparent),
      stride(0) {
  if (!enabled || !target.buffer || width <= 0 || width > 2048 || target.frame.dxX != 0 ||
      (target.frame.dxY != 1 && target.frame.dxY != -1) || (target.frame.dyX != 1 && target.frame.dyX != -1) ||
      target.frame.dyY != 0)
    return;
  stride = (width + 3) / 4;
  this->first = std::max(0, first);
  this->end = std::min(width, end);
  glyphBitmap::clipAxis(target.frame.y, target.frame.dxY, target.originY, target.originY + target.rows, this->first,
                        this->end);
  if (this->first >= this->end || top >= bottom) return;
  const size_t bytes = static_cast<size_t>(stride) * 8;
  storage = makeUniqueNoThrow<uint8_t[]>(bytes);
  if (!storage) LOG_ERR("GFX", "Packed image rows OOM (%u bytes); using pixel output", static_cast<unsigned>(bytes));
}

Writer::~Writer() { flush(); }

bool Writer::writeRow(const uint8_t* row, int screenY) {
  if (!storage) return false;
  if (screenY < top || screenY >= bottom) return true;
  const int physicalX = target.frame.x + screenY * target.frame.dyX;
  if (physicalX < 0 || physicalX >= target.width) return true;
  const int nextByte = physicalX / 8;
  if (valid && nextByte != byte) flush();
  byte = nextByte;
  const int lane = physicalX & 7;
  memcpy(storage.get() + lane * stride, row, stride);
  valid |= 0x80u >> lane;
  if (valid == 0xff) flush();
  return true;
}

void Writer::flush() {
  if (!valid) return;
  const int localY = target.frame.y + first * target.frame.dxY - target.originY;
  drawStridedBand(storage.get(), stride, valid, {width, first, end},
                  {target.buffer + static_cast<size_t>(localY) * target.stride + byte, target.stride * target.frame.dxY,
                   plane, absolute},
                  whiteAsTransparent ? WhitePixels::KeepBackground : WhitePixels::Draw);
  valid = 0;
}
}  // namespace imagePacked
#endif
