// The page of 6d07ff598 without its hint painter, which is now in ViewerHints.cpp.
#include "ViewerImagePresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <esp_rom_crc.h>

#include <algorithm>
#include <cmath>
#include <cstring>

namespace {
int packedStride(int width, ViewerImagePresentation::Packing packing) {
  using Packing = ViewerImagePresentation::Packing;
  switch (packing) {
    case Packing::ScaledGray:
      return (((width + 4) / 5) * 12 + 7) / 8;
    case Packing::Monochrome:
      return (width + 7) / 8;
    default:
      return (width + 3) / 4;
  }
}
}  // namespace

ViewerImagePresentation::ViewerImagePresentation(GfxRenderer& renderer, int x, int y, int width, int height, bool gray,
                                                 Packing packing)
    : ViewerImagePresentation(renderer, x, y, width, height, gray, packing,
                              gray && renderer.grayscaleCapabilities(HalDisplay::GrayscaleMode::Absolute).supported()) {
}
ViewerImagePresentation::ViewerImagePresentation(GfxRenderer& renderer, int x, int y, int width, int height, bool gray,
                                                 Packing packing, bool useAbsolute)
    : output{this, writeStream},
      renderer(renderer),
      x(x),
      y(y),
      width(width),
      height(height),
      stride(packedStride(width, packing)),
      rowsPerChunk(stride > 0 ? CHUNK / stride : 0),
      gray(gray),
      absolute(gray && useAbsolute),
      packing(packing) {}

bool ViewerImagePresentation::allocate(bool allowOutputInversion) {
  return allocateRows(0, height, allowOutputInversion);
}

bool ViewerImagePresentation::allocateRows(const int begin, const int end, bool allowOutputInversion) {
  if (begin < 0 || end < begin || end > height) return false;
  if (renderer.getWriteRows() != residentpanel::height() || renderer.getWriteOriginY() != 0 ||
      (!allowOutputInversion && display.isInverted()) || renderer.getRenderMode() != GfxRenderer::BW ||
      renderer.grayPlanesAreAbsolute() || renderer.getDisplayWidth() != residentpanel::width() ||
      renderer.getDisplayHeight() != residentpanel::height() || width <= 0 || height <= 0 || x < 0 || y < 0 ||
      width > renderer.getScreenWidth() - x || height > renderer.getScreenHeight() - y || !rowsPerChunk ||
      (height + rowsPerChunk - 1) / rowsPerChunk > CHUNKS)
    return false;
  for (int first = begin / rowsPerChunk * rowsPerChunk; first < end; first += rowsPerChunk) {
    auto& chunk = pixels[first / rowsPerChunk];
    if (chunk) continue;
    chunk = makeUniqueNoThrow<uint8_t[]>(stride * std::min(rowsPerChunk, height - first));
    if (!chunk) return false;
  }
  return true;
}

uint8_t* ViewerImagePresentation::row(int index) const {
  return pixels[index / rowsPerChunk].get() + (index % rowsPerChunk) * stride;
}

bool ViewerImagePresentation::writeStream(void* raw, uint32_t op, const uint8_t* bytes, size_t len) {
  auto& self = *static_cast<ViewerImagePresentation*>(raw);
  const int rowBytes = (self.width + 3) / 4;
  switch (op) {
    case 0:  // Open
      self.pixelBytes = self.headerBytes = 0;
      self.complete = false;
      return true;
    case 1:  // The decoder writes two little-endian dimensions, then packed 2-bit pixels.
      if (self.headerBytes < 4) {
        const int dim = self.headerBytes == 0 ? self.width : self.height;
        if (len != 2 || bytes[0] != (dim & 255) || bytes[1] != (dim >> 8)) return false;
        self.headerBytes += 2;
        return true;
      }
      if (len > static_cast<size_t>(rowBytes * self.height - self.pixelBytes)) return false;
      // Staged writes can span rows or split one. Destination rows can live in separate chunks.
      while (len) {
        const int offset = self.pixelBytes % rowBytes;
        const int count = std::min(rowBytes - offset, static_cast<int>(len));
        auto* dest = self.row(self.pixelBytes / rowBytes);
        if (self.packing == Packing::Monochrome) {
          if (offset == 0) memset(dest, 0, self.stride);
          const int end = std::min(self.width, (offset + count) * 4);
          for (int x = offset * 4; x < end; ++x) {
            if (((bytes[x / 4 - offset] >> (6 - (x % 4) * 2)) & 3) == 3) dest[x / 8] |= 0x80 >> (x % 8);
          }
        } else {
          memcpy(dest + offset, bytes, count);
        }
        self.pixelBytes += count;
        bytes += count;
        len -= count;
      }
      return true;
    case 2:
      self.complete = self.headerBytes == 4 && self.pixelBytes == rowBytes * self.height;
      return self.complete;
    default:
      self.complete = false;
      return false;
  }
}

bool ViewerImagePresentation::readBitmap(Bitmap& bitmap) {
  if (bitmap.getRowBytes() <= 0 || bitmap.getRowBytes() > CHUNK) return false;
  auto fileRow = makeUniqueNoThrow<uint8_t[]>(bitmap.getRowBytes());
  if (!fileRow) {
    output.shortage = true;
    return false;
  }
  for (int r = 0; r < height; ++r) {
    const auto result = bitmap.readNextRow(row(bitmap.isTopDown() ? r : height - 1 - r), fileRow.get());
    if (result != BmpReaderError::Ok) {
      output.shortage = result == BmpReaderError::OomRowBuffer || result == BmpReaderError::OomDitherer;
      return false;
    }
  }
  complete = true;
  return true;
}

PlacedSleepBitmap::PlacedSleepBitmap(const Bitmap& bitmap, const GfxRenderer& renderer, int left, int top, float cropX,
                                     float cropY)
    : PlacedSleepBitmap(bitmap, renderer, left, top, static_cast<int>(bitmap.getWidth() * cropX / 2),
                        static_cast<int>(bitmap.getHeight() * cropY / 2),
                        std::min({1.0f, renderer.getScreenWidth() / ((1.0f - cropX) * bitmap.getWidth()),
                                  renderer.getScreenHeight() / ((1.0f - cropY) * bitmap.getHeight())}),
                        cropX != 0 || cropY != 0) {}

PlacedSleepBitmap::PlacedSleepBitmap(const Bitmap& bitmap, const GfxRenderer& renderer, int left, int top, int cx,
                                     int cy, float ratio, bool crop)
    : x(left),
      y(top),
      width(std::min(renderer.getScreenWidth() - x, 1 + static_cast<int>((bitmap.getWidth() - 2 * cx - 1) * ratio))),
      height(std::min(renderer.getScreenHeight() - y, 1 + static_cast<int>((bitmap.getHeight() - 2 * cy - 1) * ratio))),
      cropLeft(cx),
      cropTop(cy),
      screenEnd(renderer.getScreenHeight() - y),
      scale(ratio),
      cropped(crop) {}

bool PlacedSleepBitmap::read(Bitmap& bitmap, bool includeWhite, void* context, Pixel pixel, bool* shortage,
                             int firstRow, int endRow) const {
  const int fileBytes = bitmap.getRowBytes();
  if (fileBytes <= 0 || fileBytes > 8192 || x < 0 || y < 0 || width <= 0 || height <= 0) return false;
  const size_t packed = (bitmap.getWidth() + 3) / 4;
  auto row = makeUniqueNoThrow<uint8_t[]>(packed + fileBytes);
  if (!row) {
    if (shortage) *shortage = true;
    return false;
  }
  // The scale is at most one, so each column either keeps or advances destX.
  // One bit per source column preserves the original floating-point placement.
  uint8_t advances[256]{};
  const int columns = bitmap.getWidth() - 2 * cropLeft;
  if (columns > static_cast<int>(sizeof(advances) * 8)) return false;
  int lastX = 0;
  for (int i = 1; i < columns; ++i) {
    const int destX = static_cast<int>(i * scale);
    if (destX != lastX) advances[i / 8] |= 1u << (i % 8);
    lastX = destX;
  }
  const bool oneBitFast = bitmap.is1Bit() && !cropped;
  bool seekFirst = firstRow >= 0;
  for (int i = 0; i < bitmap.getHeight() - cropTop; ++i) {
    const int logicalY = bitmap.isTopDown() ? i : bitmap.getHeight() - 1 - i;
    const int destY = static_cast<int>(std::floor((logicalY - cropTop) * scale));
    if (!oneBitFast && bitmap.isTopDown() && destY >= screenEnd) break;
    if (firstRow >= 0 && (y + destY < firstRow || y + destY >= endRow)) continue;
    if (seekFirst) {
      if (!bitmap.seekUnditheredRow(i)) return false;
      seekFirst = false;
    }
    const auto result = bitmap.readNextRow(row.get(), row.get() + packed);
    if (result != BmpReaderError::Ok) {
      if (shortage) *shortage = result == BmpReaderError::OomRowBuffer || result == BmpReaderError::OomDitherer;
      return false;
    }
    if (i < cropTop || destY < 0 || destY >= height || (!oneBitFast && destY >= screenEnd)) continue;
    int destX = 0;
    for (int sourceX = 0; sourceX < columns; ++sourceX) {
      destX += (advances[sourceX / 8] >> (sourceX % 8)) & 1;
      const int col = cropLeft + sourceX;
      if (destX >= width) break;
      const uint8_t level = (row[col / 4] >> (6 - 2 * (col % 4))) & 3;
      if (includeWhite || level != 3) pixel(context, x + destX, y + destY, level);
    }
  }
  return true;
}

bool ViewerImagePresentation::readPlacedBitmap(Bitmap& bitmap, const PlacedSleepBitmap& place) {
  for (int i = 0; i < height; ++i) memset(row(i), packing == Packing::ScaledGray ? 0 : 0xff, stride);
  // Later white samples overwrite gray ink. The inverted viewer accumulates monochrome ink.
  const bool includeWhite = gray && !display.isInverted();
  complete = place.read(
      bitmap, includeWhite, this,
      [](void* ctx, int x, int y, uint8_t level) {
        auto& self = *static_cast<ViewerImagePresentation*>(ctx);
        self.setPackedPixel(x - self.x, y - self.y, level);
      },
      &output.shortage);
  return complete;
}

void ViewerImagePresentation::flattenCover(const bool invert, const int first, const int end) {
  for (int y = first; y < end; ++y) {
    auto* dest = row(y);
    for (int i = 0; i < stride; ++i) {
      // Only level 3 is white in the original B/W cover draw.
      const uint8_t white = (dest[i] >> 1) & dest[i] & 0x55;
      dest[i] = (white * 3) ^ (invert ? 0xff : 0);
    }
  }
}

void ViewerImagePresentation::setPackedPixel(int column, int line, uint8_t level) {
  if (packing == Packing::ScaledGray) {
    // Five base-five pixels fit in twelve bits. Zero is untouched white.
    // Four is a white gray sample over an earlier non-white BW sample.
    constexpr unsigned weight[] = {1, 5, 25, 125, 625};
    const unsigned group = column / 5, shift = (group & 1) * 4;
    auto* data = row(line) + group * 3 / 2;
    const unsigned word = data[0] | (data[1] << 8);
    const unsigned place = weight[column % 5];
    const unsigned old = (((word >> shift) & 0xfff) / place) % 5;
    const unsigned digit = level < 3 ? level + 1 : (old ? 4 : 0);
    const unsigned next = word + ((digit - old) * place << shift);
    data[0] = next;
    data[1] = next >> 8;
    return;
  }
  auto& byte = row(line)[column / 4];
  const int shift = 6 - 2 * (column % 4);
  byte = (byte & ~(3 << shift)) | (level << shift);
}

void ViewerImagePresentation::paintImage(const XpGlyphTarget& target, uint8_t pass, ViewerRows rows) const {
  memset(target.buffer, !pass || absolute ? 0xff : 0x00, target.bufferLen);
  const XpImageTarget t{
      target.buffer, target.bufferLen, target.stride, target.originY,     target.rows,
      target.width,  target.height,    pass,          target.orientation, static_cast<uint8_t>(absolute && pass != 0)};
  for (int first = 0; first < height; first += rowsPerChunk) {
    rows(&t, x, y + first, width, std::min(rowsPerChunk, height - first), row(first), static_cast<uint8_t>(packing));
  }
}

bool ViewerImagePresentation::paintViewer(const XpGlyphTarget& target, uint8_t pass, ViewerRows rows) const {
  const auto& self = *this;
  paintImage(target, pass, rows);
  if (const auto* edge = self.hints[pass].get()) {
    for (int y = 0; y < target.rows; ++y) {
      memcpy(target.buffer + (y + 1) * target.stride - EDGE, edge + (target.originY + y) * EDGE, EDGE);
    }
  } else if (self.invertPixels) {
    for (size_t i = 0; i < target.bufferLen; ++i) target.buffer[i] = ~target.buffer[i];
  }
  return true;
}

uint32_t ViewerImagePresentation::imageGeneration() const {
  const int placement[] = {x, y, width, height, renderer.getOrientation()};
  uint32_t crc = esp_rom_crc32_le(0, reinterpret_cast<const uint8_t*>(placement), sizeof(placement));
  for (int y = 0; y < height; y += rowsPerChunk)
    crc = esp_rom_crc32_le(crc, row(y), stride * std::min(rowsPerChunk, height - y));
  return crc;
}

#endif
