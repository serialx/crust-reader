#pragma once

#include <Epub/converters/ImageToFramebufferDecoder.h>
#include <GfxRenderer.h>
#include <Memory.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "components/ResidentImageFrame.h"

using ViewerRows = decltype(&xp_viewer_packed_rows);

struct PlacedSleepBitmap {
  using Pixel = void (*)(void*, int x, int y, uint8_t level);

  PlacedSleepBitmap(const Bitmap&, const GfxRenderer&, int left, int top, float cropX, float cropY);
  bool read(Bitmap&, bool includeWhite, void*, Pixel, bool* shortage = nullptr, int firstRow = -1,
            int endRow = -1) const;
  bool readOverlay(const char* path, const Bitmap& original, void*, Pixel) const;
  const int x, y, width, height;

 private:
  PlacedSleepBitmap(const Bitmap&, const GfxRenderer&, int, int, int, int, float, bool);
  const int cropLeft, cropTop, screenEnd;
  const float scale;
  const bool cropped;
};

// Packed source pixels and the composited button-hint edge of each visible plane.
class ViewerImagePresentation {
 public:
  enum class Packing : uint8_t { TwoBit, Monochrome, ScaledGray };
  ViewerImagePresentation(GfxRenderer& renderer, int x, int y, int width, int height, bool gray,
                          Packing packing = Packing::TwoBit);
  ViewerImagePresentation(GfxRenderer& renderer, int x, int y, int width, int height, bool gray, Packing packing,
                          bool absolute);
  bool allocate(bool allowOutputInversion = false);
  bool allocateRows(int first, int end, bool allowOutputInversion = false);
  bool readCoverRows(Bitmap& bitmap, const PlacedSleepBitmap& place, int first, int end);
  bool readBitmap(Bitmap& bitmap);
  bool readPlacedBitmap(Bitmap&, const PlacedSleepBitmap&);
  void flattenCover(bool invert, int first, int end);
  bool overlayPng(const std::string& path, const RenderConfig& config);
  void setPackedPixel(int x, int y, uint8_t level);
  bool captureHints(ViewerRows rows, uint8_t flags, bool monoOnly = false);
  static bool paintLogical(void* raw, const XpGlyphTarget& band) { return paint(raw, band, 0); }
  uint32_t imageGeneration() const;
  bool paintViewer(const XpGlyphTarget& target, uint8_t pass, ViewerRows rows) const;
  bool showSleep(bool invert);
  ResidentPixelOutput output;
  bool complete = false;

 private:
  static constexpr int CHUNK = 8192, CHUNKS = 16, EDGE = 8;
  GfxRenderer& renderer;
  int x, y, width, height, stride, rowsPerChunk;
  bool gray;
  bool absolute;
  Packing packing;
  bool invertPixels = false;
  int written = 0, headerBytes = 0;
  std::unique_ptr<uint8_t[]> pixels[CHUNKS];
  std::unique_ptr<uint8_t[]> hints[3];
  bool rasterHints(ViewerRows rows, uint8_t flags, bool monoOnly);
  uint8_t* row(int y) const;
  static bool writeStream(void*, uint32_t, const uint8_t*, size_t);
  void paintImage(const XpGlyphTarget&, uint8_t pass, ViewerRows rows) const;
  static bool paint(void*, const XpGlyphTarget&, uint8_t);
};

// The viewer supplies the Rust packed-row provider. Sleep keeps its direct
// painter and does not pay for a viewer callback in the sleep image.
struct ViewerPage final : ViewerImagePresentation {
  using ViewerImagePresentation::ViewerImagePresentation;
  ViewerRows rows = nullptr;
  static bool raster(void* p, const XpGlyphTarget& target, uint8_t pass) {
    auto& page = *static_cast<ViewerPage*>(p);
    return page.paintViewer(target, pass, page.rows);
  }
  static bool logical(void* p, const XpGlyphTarget& target) { return raster(p, target, 0); }
};
#endif
