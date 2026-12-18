#include "SleepActivity.h"

#include <BitmapHelpers.h>
#include <BmpToBmpConverter.h>
#include <Epub.h>
#include <Epub/converters/PngToFramebufferConverter.h>
#include <FontCacheManager.h>
#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <HalStorage.h>
#include <I18n.h>
#include <Memory.h>
#include <ReaderProtection.h>
#include <Xtc.h>
#include <xp_ffi.h>

#include <algorithm>
#include <cmath>
#include <cstdint>
#include <cstring>
#include <limits>
#include <string>

#include "CrossPointSettings.h"
#include "CrossPointState.h"
#include "SleepCoverCache.h"
#include "SleepFrame.h"
#include "SleepOverlayPixels.h"
#include "activities/reader/ReaderSleepPage.h"
#include "activities/reader/ReaderUtils.h"
#include "activities/util/ViewerImagePresentation.h"
#include "components/UITheme.h"
#include "fontIds.h"

struct SleepCover {
  const Bitmap& bitmap;
  const std::string& path;  // cppcheck-suppress unusedStructMember // UC8253 prepareCover reopens this path.
  const Bitmap* gray = nullptr;
};

namespace {
// Metalio: B/W sleep images use the full 0xF7 waveform instead of HALF (two
// 0xFC partials), matching the clean pass before absolute gray below.
#if FREEINK_DEVICE_METALIO_EINK4
constexpr auto kSleepClean = HalDisplay::FULL_REFRESH;
#else
constexpr auto kSleepClean = HalDisplay::HALF_REFRESH;
#endif

// The absolute gray paint has no base pass. On Metalio the prior screen shows
// through it after the panel sits unpowered, so clean with 0xF7 first.
void cleanBeforeAbsoluteGray(GfxRenderer& renderer) {
#if FREEINK_DEVICE_METALIO_EINK4
  renderer.displayBuffer(HalDisplay::FULL_REFRESH);
#else
  (void)renderer;
#endif
}

HalDisplay::GrayscaleMode sleepGrayscaleMode(const GfxRenderer& renderer) {
  return renderer.grayscaleCapabilities(HalDisplay::GrayscaleMode::Direct).supported()
             ? HalDisplay::GrayscaleMode::Direct
             : HalDisplay::GrayscaleMode::Absolute;
}

bool useOriginalCoverThresholds(const GfxRenderer& renderer) {
  return renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported() &&
         SETTINGS.sleepScreenCoverFilter == CrossPointSettings::SLEEP_SCREEN_COVER_FILTER::NO_FILTER;
}

// Kept separate from normal custom sleep sources so alpha-overlay art does not mix with full-screen wallpapers.
constexpr char TRANSPARENT_SLEEP_ROOT_BMP[] = "/sleep-overlay.bmp";
constexpr char TRANSPARENT_SLEEP_ROOT_PNG[] = "/sleep-overlay.png";
constexpr char TRANSPARENT_SLEEP_DIR[] = "/.sleep-overlay";
constexpr char TRANSPARENT_SLEEP_LEGACY_DIR[] = "/sleep-overlay";
constexpr size_t MAX_SLEEP_FILE_NAME_LEN = 256;
constexpr uint8_t MIN_VISIBLE_ALPHA = 8;

struct BitmapPlacement {
  int x = 0;
  int y = 0;
  float cropX = 0.0f;
  float cropY = 0.0f;
};

struct OverlayBmpInfo {
  int width = 0;
  int height = 0;
  bool topDown = false;
  uint32_t dataOffset = 0;
  uint32_t rowBytes = 0;
};

uint16_t readLE16(HalFile& file) {
  const int c0 = file.read();
  const int c1 = file.read();
  const auto b0 = static_cast<uint8_t>(c0 < 0 ? 0 : c0);
  const auto b1 = static_cast<uint8_t>(c1 < 0 ? 0 : c1);
  return static_cast<uint16_t>(b0) | (static_cast<uint16_t>(b1) << 8);
}

uint32_t readLE32(HalFile& file) {
  const int c0 = file.read();
  const int c1 = file.read();
  const int c2 = file.read();
  const int c3 = file.read();
  const auto b0 = static_cast<uint8_t>(c0 < 0 ? 0 : c0);
  const auto b1 = static_cast<uint8_t>(c1 < 0 ? 0 : c1);
  const auto b2 = static_cast<uint8_t>(c2 < 0 ? 0 : c2);
  const auto b3 = static_cast<uint8_t>(c3 < 0 ? 0 : c3);
  return static_cast<uint32_t>(b0) | (static_cast<uint32_t>(b1) << 8) | (static_cast<uint32_t>(b2) << 16) |
         (static_cast<uint32_t>(b3) << 24);
}

bool isValidPngHeader(HalFile& file) {
  uint8_t header[29];
  return file.seek(0) && file.read(header, sizeof(header)) == static_cast<int>(sizeof(header)) &&
         xp_png_sleep_header(header, sizeof(header));
}

BitmapPlacement calculateBitmapPlacement(const int bitmapWidth, const int bitmapHeight, const GfxRenderer& renderer) {
  const auto placement =
      xp_ui_image_place(bitmapWidth, bitmapHeight, renderer.getScreenWidth(), renderer.getScreenHeight(),
                        SETTINGS.sleepScreenCoverMode == CrossPointSettings::SLEEP_SCREEN_COVER_MODE::CROP);
  return {placement.x, placement.y, placement.crop_x, placement.crop_y};
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
[[gnu::noinline]] bool showSleepBitmapBands(GfxRenderer& renderer, const Bitmap& original, const char* path,
                                            bool dither, bool thresholds) {
  const auto position = calculateBitmapPlacement(original.getWidth(), original.getHeight(), renderer);
  const int width = original.getWidth(), height = original.getHeight();
  const PlacedSleepBitmap place(original, renderer, position.x, position.y, position.cropX, position.cropY);
  const bool mapped = width != place.width || height != place.height || position.cropX != 0 || position.cropY != 0;
  const auto filter = SETTINGS.sleepScreenCoverFilter;
  auto page =
      makeUniqueNoThrow<ViewerImagePresentation>(renderer, place.x, place.y, place.width, place.height,
                                                 original.hasGreyscale() && filter == CrossPointSettings::NO_FILTER);
  if (!page || !page->allocate()) return false;
  {
    // Keep the stock bitmap and its ditherer at the first row until admission succeeds.
    HalFile input;
    if (!Storage.openFileForRead("SLP", path, input)) return false;
    Bitmap bitmap(input, dither, thresholds);
    if (bitmap.parseHeaders() != BmpReaderError::Ok || bitmap.getWidth() != original.getWidth() ||
        bitmap.getHeight() != original.getHeight() || bitmap.getBpp() != original.getBpp() ||
        !(mapped ? page->readPlacedBitmap(bitmap, place) : page->readBitmap(bitmap)))
      return false;
  }
  return page->showSleep(filter == CrossPointSettings::INVERTED_BLACK_AND_WHITE);
}
#endif

bool parseOverlayBmpHeader(HalFile& file, OverlayBmpInfo& info, const bool logErrors) {
  if (!file) return false;
  if (!file.seek(0)) return false;

  if (readLE16(file) != 0x4D42) {
    if (logErrors) LOG_ERR("SLP", "Transparent overlay is not a BMP");
    return false;
  }

  file.seekCur(8);
  info.dataOffset = readLE32(file);

  const uint32_t dibSize = readLE32(file);
  if (dibSize < 40) {
    if (logErrors) LOG_ERR("SLP", "Unsupported BMP DIB header: %u", static_cast<unsigned>(dibSize));
    return false;
  }

  info.width = static_cast<int32_t>(readLE32(file));
  const auto rawHeight = static_cast<int32_t>(readLE32(file));
  if (rawHeight == std::numeric_limits<int32_t>::min()) {
    if (logErrors) LOG_ERR("SLP", "Bad transparent overlay dimensions: %dx%d", info.width, rawHeight);
    return false;
  }
  info.topDown = rawHeight < 0;
  info.height = info.topDown ? -rawHeight : rawHeight;

  const uint16_t planes = readLE16(file);
  const uint16_t bpp = readLE16(file);
  const uint32_t compression = readLE32(file);

  // Match Bitmap::parseHeaders(): accept BI_RGB (0) and 32bpp BI_BITFIELDS (3), but keep the same
  // byte-layout assumption as custom sleep BMPs. The renderer below treats pixels as BGRA and does not parse masks.
  if (planes != 1 || bpp != 32 || !(compression == 0 || compression == 3)) {
    if (logErrors) {
      LOG_ERR("SLP", "Transparent overlay must be 32-bit BGRA BMP (planes=%u bpp=%u comp=%u)", planes, bpp,
              static_cast<unsigned>(compression));
    }
    return false;
  }

  constexpr int MAX_IMAGE_WIDTH = 2048;
  constexpr int MAX_IMAGE_HEIGHT = 3072;
  if (info.width <= 0 || info.height <= 0 || info.width > MAX_IMAGE_WIDTH || info.height > MAX_IMAGE_HEIGHT) {
    if (logErrors) LOG_ERR("SLP", "Bad transparent overlay dimensions: %dx%d", info.width, info.height);
    return false;
  }

  info.rowBytes = static_cast<uint32_t>(info.width) * 4u;
  if (!file.seek(info.dataOffset)) {
    if (logErrors) LOG_ERR("SLP", "Failed to seek transparent overlay pixel data");
    return false;
  }

  return true;
}

uint8_t bayerThreshold4x4(const int x, const int y) {
  static constexpr uint8_t BAYER_4X4[16] = {0, 128, 32, 160, 192, 64, 224, 96, 48, 176, 16, 144, 240, 112, 208, 80};
  return BAYER_4X4[((y & 0x03) << 2) | (x & 0x03)];
}

enum class TransparentOverlayPass : uint8_t { BW, GrayscaleLsb, GrayscaleMsb };

uint8_t quantizeOverlayLum(const uint8_t lum) {
  // Match Bitmap's native-palette path: 0, 85, 170, 255 map directly to levels 0..3.
  return lum >> 6;
}

template <typename PutPixel>
bool readTransparentOverlay(HalFile& file, const OverlayBmpInfo& info, const BitmapPlacement& placement,
                            const GfxRenderer& renderer, uint8_t* row, PutPixel putPixel) {
  if (!file.seek(info.dataOffset)) {
    LOG_ERR("SLP", "Failed to seek transparent overlay pixel data");
    return false;
  }

  const auto pageWidth = renderer.getScreenWidth();
  const auto pageHeight = renderer.getScreenHeight();
  const int cropPixX = std::floor(info.width * placement.cropX / 2.0f);
  const int cropPixY = std::floor(info.height * placement.cropY / 2.0f);
  const float croppedWidth = (1.0f - placement.cropX) * static_cast<float>(info.width);
  const float croppedHeight = (1.0f - placement.cropY) * static_cast<float>(info.height);

  float scale = 1.0f;
  if (croppedWidth > 0.0f && croppedHeight > 0.0f) {
    const float widthScale = static_cast<float>(pageWidth) / croppedWidth;
    const float heightScale = static_cast<float>(pageHeight) / croppedHeight;
    scale = std::min(widthScale, heightScale);
    if (scale > 1.0f) scale = 1.0f;
  }
  const bool isScaled = scale < 1.0f;

  for (int bmpY = 0; bmpY < info.height; bmpY++) {
    if (file.read(row, info.rowBytes) != static_cast<int>(info.rowBytes)) {
      LOG_ERR("SLP", "Short read in transparent overlay row %d", bmpY);
      return false;
    }

    int screenY = -cropPixY + (info.topDown ? bmpY : info.height - 1 - bmpY);
    if (isScaled) screenY = std::floor(screenY * scale);
    screenY += placement.y;

    if (screenY >= pageHeight) {
      if (info.topDown) break;
      continue;
    }
    if (screenY < 0) {
      if (!info.topDown) break;
      continue;
    }

    for (int bmpX = cropPixX; bmpX < info.width - cropPixX; bmpX++) {
      int screenX = bmpX - cropPixX;
      if (isScaled) screenX = std::floor(screenX * scale);
      screenX += placement.x;

      if (screenX >= renderer.getScreenWidth()) break;
      if (screenX < 0) continue;

      const uint8_t* pixel = row + (static_cast<size_t>(bmpX) * 4u);
      const uint8_t alpha = pixel[3];
      if (alpha < MIN_VISIBLE_ALPHA || alpha <= bayerThreshold4x4(screenX, screenY)) continue;

      const uint8_t lum = (77u * pixel[2] + 150u * pixel[1] + 29u * pixel[0]) >> 8;
      putPixel(screenX, screenY, quantizeOverlayLum(lum));
    }
  }
  return true;
}

bool renderTransparentOverlayPass(HalFile& file, const OverlayBmpInfo& info, const BitmapPlacement& placement,
                                  const GfxRenderer& renderer, uint8_t* row, const TransparentOverlayPass pass) {
  return readTransparentOverlay(file, info, placement, renderer, row, [&](int x, int y, uint8_t level) {
    if (pass == TransparentOverlayPass::BW) {
      renderer.drawPixel(x, y, level < 3);
    } else {
      const auto planePixel =
          grayPlanePixel(level, pass == TransparentOverlayPass::GrayscaleMsb, renderer.grayPlanesAreAbsolute());
      if (planePixel.write) renderer.drawPixel(x, y, planePixel.black);
    }
  });
}

// Starts a gray plane under an overlay. Absolute planes keep the B/W base; other gray planes carry only
// the overlay's gray. Cover + Transparent redraws a gray cover (set only for absolute planes) to keep its gray levels.
// Overlay gray leaves a mask plane in the framebuffer, so a later B/W update of
// the retained sleep frame (the Picco USB charge strip) needs the B/W frame back.
// Absolute planes must keep the gray baseline: restoring the B/W frame there
// makes the next fast refresh drop the grays (Picco SSD1677).
class BwFrameKeeper {
 public:
  BwFrameKeeper(GfxRenderer& renderer, const bool keep)
      : renderer(renderer), keep(keep), stored(!keep || renderer.storeBwBuffer()) {}
  ~BwFrameKeeper() {
    if (keep && stored) renderer.restoreBwBuffer();
  }
  // False when the B/W frame could not be kept; callers must skip the gray passes.
  bool ready() const { return stored; }
  BwFrameKeeper(const BwFrameKeeper&) = delete;
  BwFrameKeeper& operator=(const BwFrameKeeper&) = delete;

 private:
  GfxRenderer& renderer;
  const bool keep;
  const bool stored;
};

bool beginOverlayGrayPlane(GfxRenderer& renderer, const Bitmap* grayCover, const GfxRenderer::RenderMode plane,
                           const bool absolute) {
  if (grayCover) {
    if (grayCover->rewindToData() != BmpReaderError::Ok) return false;
    renderer.clearScreen();
  } else if (!absolute) {
    renderer.clearScreen(0x00);
  }
  renderer.setRenderMode(plane);
  if (!grayCover) return true;
  const auto placement = calculateBitmapPlacement(grayCover->getWidth(), grayCover->getHeight(), renderer);
  return renderer.drawBitmap(*grayCover, placement.x, placement.y, renderer.getScreenWidth(),
                             renderer.getScreenHeight(), placement.cropX, placement.cropY);
}

enum class AlphaOverlayResult : uint8_t { Rendered, NotAlphaOverlay, Error };
enum class AlphaScanResult : uint8_t { Useful, NotUseful, Error };

AlphaScanResult scanForUsefulAlpha(HalFile& file, const OverlayBmpInfo& info, uint8_t* row) {
  if (!file.seek(info.dataOffset)) {
    LOG_ERR("SLP", "Failed to seek transparent overlay pixel data");
    return AlphaScanResult::Error;
  }

  bool hasVisiblePixel = false;
  bool hasNonOpaquePixel = false;
  for (int bmpY = 0; bmpY < info.height; bmpY++) {
    if (file.read(row, info.rowBytes) != static_cast<int>(info.rowBytes)) {
      LOG_ERR("SLP", "Short read while checking transparent overlay row %d", bmpY);
      return AlphaScanResult::Error;
    }

    for (int bmpX = 0; bmpX < info.width; bmpX++) {
      const uint8_t alpha = row[static_cast<size_t>(bmpX) * 4u + 3u];
      hasVisiblePixel |= alpha >= MIN_VISIBLE_ALPHA;
      hasNonOpaquePixel |= alpha < 255;
      if (hasVisiblePixel && hasNonOpaquePixel) return AlphaScanResult::Useful;
    }
  }

  return AlphaScanResult::NotUseful;
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
struct PngOverlay {
  const std::string& path;
  const RenderConfig& config;
  const int sourceHeight;
};

[[gnu::noinline]] std::unique_ptr<ViewerImagePresentation> prepareCover(GfxRenderer& renderer, const SleepCover& cover,
                                                                        bool gray, const PngOverlay* png = nullptr) {
  const int width = renderer.getScreenWidth(), height = renderer.getScreenHeight();
  const int coverWidth = cover.bitmap.getWidth(), coverHeight = cover.bitmap.getHeight();
  const auto placement = calculateBitmapPlacement(coverWidth, coverHeight, renderer);
  const PlacedSleepBitmap place(cover.bitmap, renderer, placement.x, placement.y, placement.cropX, placement.cropY);
  auto frame = makeUniqueNoThrow<ViewerImagePresentation>(renderer, 0, 0, width, height, gray);
  if (!frame) return nullptr;
  HalFile file;
  if (!Storage.openFileForRead("SLP", cover.path, file)) return nullptr;
  Bitmap bitmap(file);
  if (bitmap.parseHeaders() != BmpReaderError::Ok || bitmap.getWidth() != coverWidth ||
      bitmap.getHeight() != coverHeight || bitmap.getBpp() != cover.bitmap.getBpp())
    return nullptr;
  const auto filter = SETTINGS.sleepScreenCoverFilter;
  auto read = [&](int first, int end) {
    if (!frame->readCoverRows(bitmap, place, first, end)) return false;
    if (filter != CrossPointSettings::NO_FILTER || !cover.gray)
      frame->flattenCover(filter == CrossPointSettings::INVERTED_BLACK_AND_WHITE, first, end);
    return true;
  };
  if (png) {
    // Keep only the cover rows behind the PNG while its inflate window is live.
    const int first = png->config.y;
    const int end =
        std::min(height, first + (png->config.useExactDimensions ? png->config.maxHeight : png->sourceHeight));
    if (!read(first, end) || !frame->overlayPng(png->path, png->config) || !read(0, first) || !read(end, height))
      return nullptr;
  } else if (!read(0, height)) {
    return nullptr;
  }
  frame->complete = true;
  return frame;
}

[[gnu::noinline]] bool showRegularCoverBands(GfxRenderer& renderer, const SleepCover& cover, const Bitmap& overlay,
                                             const char* path, bool gray) {
  const auto pos = calculateBitmapPlacement(overlay.getWidth(), overlay.getHeight(), renderer);
  const PlacedSleepBitmap place(overlay, renderer, pos.x, pos.y, pos.cropX, pos.cropY);
  auto frame = prepareCover(renderer, cover, gray);
  if (!frame || !place.readOverlay(path, overlay, frame.get(), [](void* ctx, int x, int y, uint8_t level) {
        static_cast<ViewerImagePresentation*>(ctx)->setPackedPixel(x, y, level);
      }))
    return false;
  if (!frame->showSleep(false)) return false;
  LOG_INF("SLP", "Cover and regular BMP admitted");
  return true;
}

[[gnu::noinline]] bool showPngCoverBands(GfxRenderer& renderer, const SleepCover& cover, const PngOverlay& overlay) {
  auto frame = prepareCover(renderer, cover, true, &overlay);
  if (!frame || !frame->showSleep(false)) return false;
  LOG_INF("SLP", "Cover and PNG admitted");
  return true;
}

[[gnu::noinline]] bool showSleepOverlayBitmap(GfxRenderer& renderer, const SleepCover* cover, DetachedRows* background,
                                              bool invert, const char* path, const Bitmap& bitmap) {
  if (cover) return showRegularCoverBands(renderer, *cover, bitmap, path, cover->gray || bitmap.hasGreyscale());
  if (!background) return false;
  const auto placement = calculateBitmapPlacement(bitmap.getWidth(), bitmap.getHeight(), renderer);
  const PlacedSleepBitmap place(bitmap, renderer, placement.x, placement.y, placement.cropX, placement.cropY);
  auto artwork = makeUniqueNoThrow<SleepOverlayPixels>(renderer, *background, invert);
  return artwork && place.readOverlay(path, bitmap, artwork.get(), [](void* ctx, int x, int y, uint8_t level) {
    static_cast<SleepOverlayPixels*>(ctx)->pixel(x, y, level);
  }) && artwork->show(bitmap.hasGreyscale());
}

[[gnu::noinline]] bool showAlphaCoverBands(GfxRenderer& renderer, const SleepCover& cover, HalFile& overlay,
                                           const OverlayBmpInfo& info, const BitmapPlacement& placement, uint8_t* row) {
  auto frame = prepareCover(renderer, cover, true);
  if (!frame) return false;
  if (!readTransparentOverlay(overlay, info, placement, renderer, row,
                              [&](int x, int y, uint8_t level) { frame->setPackedPixel(x, y, level); }))
    return false;
  if (!frame->showSleep(false)) return false;
  LOG_INF("SLP", "Cover and alpha BMP admitted");
  return true;
}
#endif

AlphaOverlayResult tryRenderTransparentOverlayBmp(HalFile& file, GfxRenderer& renderer, const char* pathForLog,
                                                  bool banded, const SleepCover* cover, DetachedRows* background,
                                                  bool invert) {
  const Bitmap* grayCover = cover ? cover->gray : nullptr;
  OverlayBmpInfo info;
  if (!parseOverlayBmpHeader(file, info, false)) return AlphaOverlayResult::NotAlphaOverlay;

  const auto placement = calculateBitmapPlacement(info.width, info.height, renderer);
  auto row = makeUniqueNoThrow<uint8_t[]>(info.rowBytes);
  if (!row) {
    LOG_ERR("SLP", "OOM: transparent overlay row (%u bytes)", static_cast<unsigned>(info.rowBytes));
    return AlphaOverlayResult::Error;
  }

  const auto alphaScanResult = scanForUsefulAlpha(file, info, row.get());
  if (alphaScanResult == AlphaScanResult::Error) return AlphaOverlayResult::Error;
  if (alphaScanResult == AlphaScanResult::NotUseful) return AlphaOverlayResult::NotAlphaOverlay;

  LOG_DBG("SLP", "Rendering transparent overlay: %s (%dx%d)", pathForLog, info.width, info.height);

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (banded && background && !cover) {
    auto art = makeUniqueNoThrow<SleepOverlayPixels>(renderer, *background, invert);
    if (art &&
        readTransparentOverlay(file, info, placement, renderer, row.get(),
                               [&](int x, int y, uint8_t level) { art->pixel(x, y, level); }) &&
        art->show(true))
      return AlphaOverlayResult::Rendered;
  }
  if (banded && cover && display.usesBandPath() &&
      showAlphaCoverBands(renderer, *cover, file, info, placement, row.get()))
    return AlphaOverlayResult::Rendered;
  if (banded) return AlphaOverlayResult::Error;
#else
  (void)banded;
#endif
  if (!renderTransparentOverlayPass(file, info, placement, renderer, row.get(), TransparentOverlayPass::BW))
    return AlphaOverlayResult::Error;
  const bool absolute = renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported();
  const BwFrameKeeper bwFrame(renderer, !absolute);
  if (!bwFrame.ready()) {
    renderer.displayBuffer(kSleepClean);
    return AlphaOverlayResult::Rendered;
  }
  if (absolute) {
    cleanBeforeAbsoluteGray(renderer);
    if (!renderer.displayGrayscaleBase(sleepGrayscaleMode(renderer))) return AlphaOverlayResult::Error;
  } else {
    renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
  }

  // Absolute planes retain B/W background bits; each visible overlay pixel is rewritten in both passes.
  if (!beginOverlayGrayPlane(renderer, grayCover, GfxRenderer::GRAYSCALE_LSB, absolute) ||
      !renderTransparentOverlayPass(file, info, placement, renderer, row.get(), TransparentOverlayPass::GrayscaleLsb)) {
    renderer.setRenderMode(GfxRenderer::BW);
    // Keep the current display instead of trying another overlay with a
    // framebuffer that now contains an incomplete gray plane.
    return AlphaOverlayResult::Rendered;
  }
  renderer.copyGrayscaleLsbBuffers();

  if (!beginOverlayGrayPlane(renderer, grayCover, GfxRenderer::GRAYSCALE_MSB, absolute) ||
      !renderTransparentOverlayPass(file, info, placement, renderer, row.get(), TransparentOverlayPass::GrayscaleMsb)) {
    renderer.setRenderMode(GfxRenderer::BW);
    return AlphaOverlayResult::Rendered;
  }
  renderer.copyGrayscaleMsbBuffers();

  renderer.displayGrayBuffer();
  renderer.setRenderMode(GfxRenderer::BW);
  return AlphaOverlayResult::Rendered;
}

enum class SleepRecentKind : uint8_t { Standard, Overlay };

HalFile findNextSleepCandidate(HalFile& dir, const SleepRecentKind recentKind, char* name) {
  for (auto dirFile = dir.openNextFile(); dirFile; dirFile = dir.openNextFile()) {
    if (dirFile.isDirectory()) continue;

    dirFile.getName(name, MAX_SLEEP_FILE_NAME_LEN);
    if (name[0] == '\0' || name[0] == '.') continue;

    const bool isBmp = FsHelpers::hasBmpExtension(name);
    const bool isPng = recentKind == SleepRecentKind::Overlay && FsHelpers::hasPngExtension(std::string_view{name});
    if (!isBmp && !isPng) {
      LOG_DBG("SLP", "Skipping unsupported sleep image: %s", name);
      continue;
    }

    return dirFile;
  }
  return {};
}

bool isValidSleepCandidate(HalFile& file, const char* name) {
  if (FsHelpers::hasPngExtension(std::string_view{name})) return isValidPngHeader(file);
  Bitmap bitmap(file);
  return bitmap.parseHeaders() == BmpReaderError::Ok;
}

HalFile openSleepCandidate(const char* dirPath, uint16_t localIndex, SleepRecentKind recentKind, char* name) {
  auto dir = Storage.open(dirPath);
  if (!dir || !dir.isDirectory()) return {};
  for (uint16_t index = 0; index < localIndex; ++index) {
    if (!findNextSleepCandidate(dir, recentKind, name)) return {};
  }
  return findNextSleepCandidate(dir, recentKind, name);
}

bool selectRandomSleepFile(const char* firstDirPath, const char* secondDirPath, const SleepRecentKind recentKind,
                           std::string& selectedPath) {
  selectedPath.clear();
  auto name = makeUniqueNoThrow<char[]>(MAX_SLEEP_FILE_NAME_LEN);
  if (!name) {
    LOG_ERR("SLP", "OOM: sleep filename buffer");
    return false;
  }

  constexpr size_t DIRECTORY_COUNT = 2;
  const char* dirPaths[DIRECTORY_COUNT] = {firstDirPath, secondDirPath};
  uint16_t directoryCounts[DIRECTORY_COUNT] = {};
  uint16_t fileCount = 0;
  for (size_t i = 0; i < DIRECTORY_COUNT; i++) {
    auto dir = Storage.open(dirPaths[i]);
    if (!dir || !dir.isDirectory()) continue;

    const auto remainingCapacity = static_cast<uint16_t>(UINT16_MAX - fileCount);
    while (directoryCounts[i] < remainingCapacity && findNextSleepCandidate(dir, recentKind, name.get())) {
      directoryCounts[i]++;
    }
    fileCount = static_cast<uint16_t>(fileCount + directoryCounts[i]);
  }

  if (fileCount == 0) return false;

  auto& cycle = recentKind == SleepRecentKind::Overlay ? APP_STATE.overlayCycle : APP_STATE.sleepCycle;
  auto nextCycle = cycle;
  const uint16_t lastShown = (cycle.count & 0xffff) == fileCount ? cycle.state & 0xffff : UINT16_MAX;
  uint16_t index = nextCycle.next(fileCount);
  bool wrapped = false;
  std::unique_ptr<uint8_t[]> validCandidates;
  const auto candidateBit = [](uint32_t index) { return 1u << (index % 8); };
  for (uint16_t attempted = 0; attempted < fileCount; ++attempted) {
    if (!validCandidates || (validCandidates[index / 8] & candidateBit(index))) {
      const size_t directoryIndex = index < directoryCounts[0] ? 0 : 1;
      const uint16_t localIndex = directoryIndex == 0 ? index : index - directoryCounts[0];
      const char* dirPath = dirPaths[directoryIndex];
      auto file = openSleepCandidate(dirPath, localIndex, recentKind, name.get());
      if (!file) return !selectedPath.empty();

      if (validCandidates || isValidSleepCandidate(file, name.get())) {
        const bool deferredLast = !selectedPath.empty();
        selectedPath.reserve(strlen(dirPath) + 1 + strlen(name.get()));
        selectedPath = dirPath;
        selectedPath += '/';
        selectedPath += name.get();
        // Repeat the last image only if this search finds no other valid candidate.
        if (index != lastShown) {
          if (wrapped || deferredLast) nextCycle.restartAtCurrent(wrapped);
          cycle = nextCycle;
          APP_STATE.saveToFile();
          return true;
        }
      } else {
        // Validate in directory order once, then retry in shuffle order using one bit per candidate.
        file.close();
        const size_t bitmapBytes = (static_cast<size_t>(fileCount) + 7) / 8;
        validCandidates = makeUniqueNoThrow<uint8_t[]>(bitmapBytes);
        if (!validCandidates) {
          LOG_ERR("SLP", "OOM: sleep candidate map (%zu bytes)", bitmapBytes);
          return !selectedPath.empty();
        }
        uint32_t candidateIndex = 0;
        for (size_t i = 0; i < DIRECTORY_COUNT; ++i) {
          if (directoryCounts[i] == 0) continue;
          auto dir = Storage.open(dirPaths[i]);
          if (!dir || !dir.isDirectory()) return !selectedPath.empty();
          for (uint16_t entry = 0; entry < directoryCounts[i]; ++entry, ++candidateIndex) {
            auto candidate = findNextSleepCandidate(dir, recentKind, name.get());
            if (!candidate) return !selectedPath.empty();
            if (candidateIndex != index && isValidSleepCandidate(candidate, name.get())) {
              validCandidates[candidateIndex / 8] |= candidateBit(candidateIndex);
            }
          }
        }
      }
    }

    if (attempted + 1 == fileCount) break;
    if ((nextCycle.count >> 16) == 0) {
      // Walk the same permutation past its boundary until a valid file is found.
      nextCycle.count |= static_cast<uint32_t>(fileCount) << 16;
      wrapped = true;
    }
    index = nextCycle.next(fileCount);
  }
  return !selectedPath.empty();
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
struct SleepBackground {
  DetachedRows& page;
  bool invert;

  void copy(uint8_t* dest, const uint8_t* source, size_t n) const {
    if (invert) {
      for (size_t i = 0; i < n; ++i) dest[i] = ~source[i];
    } else {
      if (dest != source) memcpy(dest, source, n);
    }
  }

  bool present(GfxRenderer& renderer) {
    auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, XpUiScene{});
    return frame &&
           frame->prepareRaster(
               [](void* ctx, const XpGlyphTarget& strip) {
                 const auto& old = *static_cast<SleepBackground*>(ctx);
                 if (old.page) {
                   const auto* data = old.page.band(strip.originY, strip.rows);
                   if (!data) return false;
                   old.copy(strip.buffer, data, strip.bufferLen);
                 } else {
                   memset(strip.buffer, 0xff, strip.bufferLen);
                 }
                 return true;
               },
               this, nullptr, page.redrawScratch()) &&
           frame->presentMessage(tr(STR_ENTERING_SLEEP));
  }
};
#endif

bool drawSleepPopupPreservingFrame(const GfxRenderer& renderer) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int frameThickness = metrics.popupFrameThickness;
  const int popupY = static_cast<int>(renderer.getScreenHeight() * metrics.popupTopOffsetRatio);
  const int popupHeight = renderer.getLineHeight(UI_12_FONT_ID) + metrics.popupMarginY * 2;
  const int bandTop = std::max(0, popupY - frameThickness);
  const int bandBottom = std::min(renderer.getScreenHeight(), popupY + popupHeight + frameThickness);
  const int bandHeight = bandBottom - bandTop;
  const size_t bandBytes = renderer.getRegionByteSize(0, bandTop, renderer.getScreenWidth(), bandHeight);

  auto savedBand = makeUniqueNoThrow<uint8_t[]>(bandBytes);
  if (!savedBand) {
    LOG_ERR("SLP", "OOM: sleep popup background (%u bytes)", static_cast<unsigned>(bandBytes));
    return false;
  }
  if (!renderer.copyRegionToBuffer(0, bandTop, renderer.getScreenWidth(), bandHeight, savedBand.get(), bandBytes)) {
    LOG_ERR("SLP", "Failed to save sleep popup background");
    return false;
  }

  GUI.drawPopup(renderer, tr(STR_ENTERING_SLEEP));
  if (!renderer.copyBufferToRegion(0, bandTop, renderer.getScreenWidth(), bandHeight, savedBand.get(), bandBytes)) {
    LOG_ERR("SLP", "Failed to restore sleep popup background");
    return false;
  }
  return true;
}

void releaseSleepFontCaches(const GfxRenderer& renderer) {
  if (auto* fcm = renderer.getFontCacheManager()) {
    LOG_DBG("SLP", "Free heap before SD font cache release: %d bytes", ESP.getFreeHeap());
    fcm->releaseSdFontCaches();
    LOG_DBG("SLP", "Free heap after SD font cache release: %d bytes", ESP.getFreeHeap());
  }
}

}  // namespace

const Bitmap* SleepActivity::grayCover() {
  const auto* cover = drawing().cover;
  return cover ? cover->gray : nullptr;
}

XpUiSleepPlan SleepActivity::planForEntry() const {
  return xp_ui_sleep_plan(
      SETTINGS.sleepScreen, fromTimeout,
      SETTINGS.quickResumeSleepScreen == CrossPointSettings::QUICK_RESUME_SLEEP_SCREEN::QUICK_RESUME_AFTER_TIMEOUT,
      APP_STATE.lastSleepFromReader, display.isInverted());
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
namespace {
// Activity teardown can submit a replacement after the old model has been frozen.
bool replaySleepUnderlay(void* owner, PresentationSource::Use use, void* context, DetachedRows*, bool) {
  auto* rows = static_cast<DetachedRows*>(owner);
  if (!rows || !use || !rows->prepare()) return false;
  PresentationSource::deliver(*rows, use, context, nullptr);
  return true;
}

bool captureSleepUnderlay(GfxRenderer& renderer, DetachedRows& rows, bool repeat) {
  rows.forSleep = true;
  if (const auto* source = renderer.displayedSource()) return source->captureDetachedRows(rows, repeat);
  return false;
}
}  // namespace

void SleepActivity::prepareForSleep() {
  if (!display.usesBandPath()) return;
  auto* entry = std::get_if<Entering>(&state);
  if (!entry) return;
  const auto plan = planForEntry();
  entry->previous.allowChangedSource = plan.route == XP_UI_SLEEP_QUICK;
  if (captureSleepUnderlay(renderer, entry->previous, plan.preserve_frame)) {
    renderer.publishPresentation(&entry->previous, replaySleepUnderlay);
  }
  endReaderSleepPage();
}
#endif

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
[[gnu::noinline]] void SleepActivity::refreshSleepSource(const XpUiSleepPlan& plan, DetachedRows& previous) {
  RenderLock lock(RenderLock::Mode::Try);
  const auto* latest = lock.ownsLock() ? renderer.displayedSource() : nullptr;
  const bool frozen = latest && latest->owner == &previous && latest->replay == replaySleepUnderlay;
  renderer.endSleepUnderlay(previous);
  if (frozen) return;
  // An activity exit can replace the captured page, for example with the viewer's white screen.
  previous.reset();
  previous.allowChangedSource = plan.route == XP_UI_SLEEP_QUICK;
  if (lock.ownsLock()) captureSleepUnderlay(renderer, previous, plan.preserve_frame);
}

[[gnu::noinline]] void SleepActivity::showQuickSleep(DetachedRows& previous) {
  const bool shown = previous.prepare() && paintBootView(XP_UI_BOOT_MOON, XP_UI_NONE, {.underlay = &previous});
  previous.reset();
  if (shown) return;
  if (Storage.exists(SLEEP_FRAME_FILE)) Storage.remove(SLEEP_FRAME_FILE);
  display.setInverted(false);
  SleepStandby standby;
  if (reserveSleepScreen(standby, true)) {
    display.swapIdleResidentSource(standby.parked);
    renderer.displayBuffer(kSleepClean);
  }
}

[[gnu::noinline]] void SleepActivity::prepareSleepArtwork(const XpUiSleepPlan& plan, SleepStandby& standby,
                                                          DetachedRows& previous, DetachedRows& background) {
  const auto orientation = renderer.getOrientation();
  if (APP_STATE.lastSleepFromReader) renderer.setOrientation(GfxRenderer::Portrait);
  reserveSleepScreen(standby, plan.dark_default);
  renderer.setOrientation(orientation);
  if (APP_STATE.lastSleepFromReader) ReaderUtils::applyOrientation(renderer, SETTINGS.orientation);
  if (standby.parked) {
    previous.prepare();
    SleepBackground underlay{previous, plan.invert_frame != 0};
    underlay.present(renderer);
  }
  if (plan.preserve_frame && previous.releasePixels()) background.swap(previous);
  previous.reset();
  if (APP_STATE.lastSleepFromReader) renderer.setOrientation(GfxRenderer::Portrait);
  if (gpio.isUsbConnected()) display.refreshVcom();
}
#endif

void SleepActivity::onEnter() {
  Activity::onEnter();
  const auto plan = planForEntry();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    auto& previous = std::get<Entering>(state).previous;
    refreshSleepSource(plan, previous);
    if (plan.route == XP_UI_SLEEP_QUICK) return showQuickSleep(previous);
    if (plan.normalize_polarity) display.setInverted(false);
    SleepStandby standby;
    DetachedRows background;
    prepareSleepArtwork(plan, standby, previous, background);
    state.emplace<Drawing>(Drawing{plan});
    renderSleepRoute(plan.route, &background);
    // A transparent overlay can rebuild the reader status from SD glyphs during transfer.
    if (plan.release_fonts) releaseSleepFontCaches(renderer);
    if (standby.parked && drawing().plan.route == XP_UI_SLEEP_DEFAULT) {
      display.swapIdleResidentSource(standby.parked);
      renderer.displayBuffer(kSleepClean);
    }
    return;
  }
#endif
  if (plan.normalize_polarity) display.setInverted(false);
  if (plan.invert_frame) renderer.invertScreen();
  if (plan.route != XP_UI_SLEEP_QUICK) {
    if (APP_STATE.lastSleepFromReader) ReaderUtils::applyOrientation(renderer, SETTINGS.orientation);
    if (plan.preserve_frame)
      drawSleepPopupPreservingFrame(renderer);
    else
      GUI.drawPopup(renderer, tr(STR_ENTERING_SLEEP));
    if (APP_STATE.lastSleepFromReader) renderer.setOrientation(GfxRenderer::Orientation::Portrait);
    if (gpio.isUsbConnected()) display.refreshVcom();
    if (plan.release_fonts) releaseSleepFontCaches(renderer);
  }
  state.emplace<Drawing>(Drawing{plan});
  renderSleepRoute(plan.route);
}

void SleepActivity::renderSleepRoute(const uint8_t route, DetachedRows* background) {
  switch (static_cast<XpUiSleepRoute>(route)) {
    case XP_UI_SLEEP_DEFAULT:
      return renderDefaultSleepScreen();
    case XP_UI_SLEEP_CUSTOM:
      return renderCustomSleepScreen();
    case XP_UI_SLEEP_COVER:
      if (renderCoverSleepScreen(background)) return;
      return renderSleepRoute(drawing().plan.fallback, background);
    case XP_UI_SLEEP_OVERLAY:
      return renderTransparentCustomSleepScreen(background);
    case XP_UI_SLEEP_BLANK:
      return renderBlankSleepScreen();
    case XP_UI_SLEEP_QUICK:
      return renderLastScreenSleepScreen();
  }
  LOG_ERR("RUI", "Invalid sleep route: %u", route);
}

SleepActivity::BmpProbe SleepActivity::renderScreenReadyBmp(HalFile& file, const char* path, bool& nativePalette) {
  Bitmap source(file);
  if (source.parseHeaders() != BmpReaderError::Ok) return BmpProbe::Invalid;
  nativePalette = source.hasNativePalette();
  if (source.getWidth() != renderer.getScreenWidth() || source.getHeight() != renderer.getScreenHeight() ||
      !nativePalette)
    return BmpProbe::NeedsConversion;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    renderBlankSleepScreen();
    return showSleepBitmapBands(renderer, source, path, false, false) ? BmpProbe::Rendered : BmpProbe::Refused;
  }
#endif
  renderBitmapSleepScreen(source);
  return BmpProbe::Rendered;
}

SleepActivity::BmpProbe SleepActivity::renderBmpFile(HalFile& file, const char* path, const BmpSource source,
                                                     const bool originalThresholds) {
  Bitmap bitmap(file, source == BmpSource::Original, originalThresholds);
  if (bitmap.parseHeaders() != BmpReaderError::Ok) return BmpProbe::Invalid;
  if (source == BmpSource::Cache && !bitmap.hasCompletePixelData()) return BmpProbe::Invalid;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    renderBlankSleepScreen();
    return showSleepBitmapBands(renderer, bitmap, path, source == BmpSource::Original, originalThresholds)
               ? BmpProbe::Rendered
               : BmpProbe::Refused;
  }
#endif
  renderBitmapSleepScreen(bitmap);
  return BmpProbe::Rendered;
}

bool SleepActivity::renderCustomSleepBmp(const std::string& path) {
  HalFile file;
  if (!Storage.openFileForRead("SLP", path, file)) return false;
  LOG_DBG("SLP", "Loading: %s", path.c_str());
  bool nativePalette = false;
  switch (renderScreenReadyBmp(file, path.c_str(), nativePalette)) {
    case BmpProbe::Refused:
    case BmpProbe::Invalid:
      return false;
    case BmpProbe::Rendered:
      return true;
    case BmpProbe::NeedsConversion:
      break;
  }

  const bool thresholds = useOriginalCoverThresholds(renderer);
  {
    // Like book covers: scale and dither once into a cached screen-sized BMP, then draw it without dithering.
    const bool crop = SETTINGS.sleepScreenCoverMode == CrossPointSettings::SLEEP_SCREEN_COVER_MODE::CROP;
    // Same-sized BMPs share a byte count, so the key also needs the modification time.
    SleepCoverCache::Paths paths;
    if (SleepCoverCache::makePaths(paths, path, file.size(), file.modificationTime(), renderer.getScreenWidth(),
                                   renderer.getScreenHeight(), crop, thresholds, nativePalette, panelGrayLevelsTag())) {
      if (!Storage.exists(paths.final)) {
        HalFile out;
        bool ok = Storage.openFileForWrite("SLP", paths.temp, out) &&
                  BmpToBmpConverter::bmpFileToBmpStream(file, out, crop, thresholds);
        if (out.isOpen()) ok = out.close() && ok;
        ok = ok && Storage.rename(paths.temp, paths.final);
        if (!ok) Storage.remove(paths.temp);
      }
      HalFile cached;
      if (Storage.openFileForRead("SLP", paths.final, cached)) {
        const auto result = renderBmpFile(cached, paths.final, BmpSource::Cache);
        if (result == BmpProbe::Rendered) return true;
        if (result == BmpProbe::Refused) return false;
        cached.close();
        Storage.remove(paths.final);
      }
    }
    LOG_ERR("SLP", "Sleep image conversion failed; drawing %s directly", path.c_str());
  }

  return renderBmpFile(file, path.c_str(), BmpSource::Original, thresholds) == BmpProbe::Rendered;
}

void SleepActivity::renderCustomSleepScreen() {
  // /sleep.bmp on the SD root takes priority over both custom sleep directories.
  if (renderCustomSleepBmp("/sleep.bmp")) return;

  std::string selectedPath;
  selectRandomSleepFile("/.sleep", "/sleep", SleepRecentKind::Standard, selectedPath);
  if (!selectedPath.empty()) {
    delay(100);
    if (renderCustomSleepBmp(selectedPath)) return;
  }

  renderDefaultSleepScreen();
}

void SleepActivity::renderDefaultSleepScreen() {
  if (!drawing().plan.preserve_frame) renderBlankSleepScreen();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    drawing().plan.route = XP_UI_SLEEP_DEFAULT;
    return;
  }
#endif
  if (!paintBootView(XP_UI_BOOT_SLEEP, XP_UI_NONE, ViewData{tr(STR_SLEEPING)})) return;
  if (drawing().plan.dark_default) renderer.invertScreen();
  renderer.displayBuffer(kSleepClean);
}

void SleepActivity::renderBitmapSleepScreen(const Bitmap& bitmap, const bool preserveBackground) {
  const auto pageWidth = renderer.getScreenWidth();
  const auto pageHeight = renderer.getScreenHeight();
  const auto placement = calculateBitmapPlacement(bitmap.getWidth(), bitmap.getHeight(), renderer);
  const int x = placement.x;
  const int y = placement.y;
  const float cropX = placement.cropX;
  const float cropY = placement.cropY;

  LOG_DBG("SLP", "bitmap %d x %d, screen %d x %d", bitmap.getWidth(), bitmap.getHeight(), pageWidth, pageHeight);
  LOG_DBG("SLP", "drawing to %d x %d", x, y);
  const bool cleanFirst = !preserveBackground && SETTINGS.sleepScreen != CrossPointSettings::COVER_TRANSPARENT;
  if (cleanFirst) renderBlankSleepScreen();
  if (!preserveBackground) {
    renderer.clearScreen();
  }

  const bool hasGreyscale = (bitmap.hasGreyscale() || (preserveBackground && grayCover())) &&
                            (preserveBackground || SETTINGS.sleepScreenCoverFilter ==
                                                       CrossPointSettings::SLEEP_SCREEN_COVER_FILTER::NO_FILTER);

  if (!renderer.drawBitmap(bitmap, x, y, pageWidth, pageHeight, cropX, cropY, preserveBackground)) {
    renderer.displayBuffer(kSleepClean);
    return;
  }

  if (!preserveBackground &&
      SETTINGS.sleepScreenCoverFilter == CrossPointSettings::SLEEP_SCREEN_COVER_FILTER::INVERTED_BLACK_AND_WHITE) {
    renderer.invertScreen();
  }

  // Cover + Transparent: the B/W cover is the overlay's background; the overlay renderers redraw its gray planes.
  if (drawing().cover && &drawing().cover->bitmap == &bitmap) {
    auto& cover = *drawing().cover;
    if (hasGreyscale && renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported()) {
      cover.gray = &bitmap;
    }
    renderTransparentCustomSleepScreen();
    cover.gray = nullptr;
    return;
  }

  const bool absolute = hasGreyscale && renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported();
  const BwFrameKeeper bwFrame(renderer, hasGreyscale && !absolute);
  if (!bwFrame.ready()) {
    renderer.displayBuffer(kSleepClean);
    return;
  }
  if (absolute) {
    if (!cleanFirst) cleanBeforeAbsoluteGray(renderer);
    if (!renderer.displayGrayscaleBase(sleepGrayscaleMode(renderer))) return;
  } else if (hasGreyscale) {
    // OEM grayscale pipeline base. Must stay HALF: the gray nudge LUT is
    // calibrated against the pixel state the single-pass HALF waveform leaves
    // behind. A FULL (GC) base parks pixels in a different charge state and
    // the differential nudge then lands unevenly (blotchy noise in gray areas).
    renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
  } else {
    renderer.displayBuffer(kSleepClean);
  }

  if (hasGreyscale) {
    bool ready = true;
    for (const auto plane : {GfxRenderer::GRAYSCALE_LSB, GfxRenderer::GRAYSCALE_MSB}) {
      if (bitmap.rewindToData() != BmpReaderError::Ok) {
        ready = false;
        break;
      }
      if (preserveBackground) {
        if (!beginOverlayGrayPlane(renderer, grayCover(), plane, absolute)) {
          ready = false;
          break;
        }
      } else {
        renderer.clearScreen(absolute ? 0xFF : 0x00);
        renderer.setRenderMode(plane);
      }
      if (!renderer.drawBitmap(bitmap, x, y, pageWidth, pageHeight, cropX, cropY, preserveBackground)) {
        ready = false;
        break;
      }
      if (plane == GfxRenderer::GRAYSCALE_LSB)
        renderer.copyGrayscaleLsbBuffers();
      else
        renderer.copyGrayscaleMsbBuffers();
    }
    if (ready)
      renderer.displayGrayBuffer();
    else
      LOG_ERR("SLP", "Incomplete grayscale image; keeping the current display");
    renderer.setRenderMode(GfxRenderer::BW);
  }
}

bool SleepActivity::renderSleepOverlayFile(HalFile& file, const char* pathForLog, DetachedRows* background) {
  const bool banded = display.usesBandPath();
  const auto alphaResult = tryRenderTransparentOverlayBmp(file, renderer, pathForLog, banded, drawing().cover,
                                                          background, drawing().plan.invert_frame);
  if (alphaResult == AlphaOverlayResult::Rendered) return true;
  if (alphaResult == AlphaOverlayResult::Error) return false;
  return renderRegularSleepOverlay(file, pathForLog, background);
}

// The earlier alpha decoder never needs the ordinary BMP parser on its stack.
[[gnu::noinline]] bool SleepActivity::renderRegularSleepOverlay(HalFile& file, const char* pathForLog,
                                                                DetachedRows* background) {
  Bitmap bitmap(file);
  const auto parseResult = bitmap.parseHeaders();
  if (parseResult != BmpReaderError::Ok) {
    LOG_ERR("SLP", "Invalid sleep overlay BMP %s: %s", pathForLog, Bitmap::errorToString(parseResult));
    return false;
  }

  LOG_DBG("SLP", "Rendering regular BMP sleep overlay: %s (%dx%d)", pathForLog, bitmap.getWidth(), bitmap.getHeight());
  // drawBitmap leaves white pixels untouched; skipping the initial clear makes
  // them transparent while retaining the existing grayscale pipeline.
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath())
    return showSleepOverlayBitmap(renderer, drawing().cover, background, drawing().plan.invert_frame, pathForLog,
                                  bitmap);
#endif
  renderBitmapSleepScreen(bitmap, true);
  return true;
}

bool SleepActivity::renderTransparentOverlayPng(const std::string& path, DetachedRows* background) {
  ImageDimensions dimensions;
  if (!PngToFramebufferConverter::getDimensionsStatic(path, dimensions)) return false;

  const auto placement = calculateBitmapPlacement(dimensions.width, dimensions.height, renderer);
  RenderConfig config;
  config.x = placement.x;
  config.y = placement.y;
  config.maxWidth = renderer.getScreenWidth();
  config.maxHeight = renderer.getScreenHeight();
  config.useDithering = false;
  config.sourceCropX = placement.cropX;
  config.sourceCropY = placement.cropY;
  config.useExactDimensions = placement.cropX > 0.0f || placement.cropY > 0.0f;
  config.preserveAlpha = true;

  PngToFramebufferConverter converter;
  LOG_DBG("SLP", "Rendering transparent PNG overlay: %s (%dx%d)", path.c_str(), dimensions.width, dimensions.height);

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    if (drawing().cover) return showPngCoverBands(renderer, *drawing().cover, {path, config, dimensions.height});
    if (!background) return false;
    auto art = makeUniqueNoThrow<SleepOverlayPixels>(renderer, *background, drawing().plan.invert_frame);
    return art && art->readPng(path, config) && art->show(true);
  }
#endif
  if (!converter.decodeToFramebuffer(path, renderer, config)) return false;
  const bool absolute = renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported();
  const BwFrameKeeper bwFrame(renderer, !absolute);
  if (!bwFrame.ready()) {
    renderer.displayBuffer(kSleepClean);
    return true;
  }
  if (absolute) {
    // The cover replaces the previous screen, so clean it like the BMP paths do.
    if (drawing().cover) cleanBeforeAbsoluteGray(renderer);
    if (!renderer.displayGrayscaleBase(sleepGrayscaleMode(renderer))) return false;
  } else {
    renderer.displayGrayscaleBase(HalDisplay::HALF_REFRESH);
  }

  // Absolute planes retain B/W background bits; each visible overlay pixel is rewritten in both passes.
  if (!beginOverlayGrayPlane(renderer, grayCover(), GfxRenderer::GRAYSCALE_LSB, absolute) ||
      !converter.decodeToFramebuffer(path, renderer, config)) {
    renderer.setRenderMode(GfxRenderer::BW);
    return true;
  }
  renderer.copyGrayscaleLsbBuffers();

  if (!beginOverlayGrayPlane(renderer, grayCover(), GfxRenderer::GRAYSCALE_MSB, absolute) ||
      !converter.decodeToFramebuffer(path, renderer, config)) {
    renderer.setRenderMode(GfxRenderer::BW);
    return true;
  }
  renderer.copyGrayscaleMsbBuffers();

  renderer.displayGrayBuffer();
  renderer.setRenderMode(GfxRenderer::BW);
  return true;
}

bool SleepActivity::renderSleepOverlayPath(const std::string& path, DetachedRows* background) {
  if (FsHelpers::hasPngExtension(path)) {
    return Storage.exists(path.c_str()) && renderTransparentOverlayPng(path, background);
  }

  HalFile file;
  return Storage.openFileForRead("SLP", path, file) && renderSleepOverlayFile(file, path.c_str(), background);
}

void SleepActivity::renderTransparentCustomSleepScreen(DetachedRows* background) {
  if (renderSleepOverlayPath(TRANSPARENT_SLEEP_ROOT_BMP, background)) return;
  if (renderSleepOverlayPath(TRANSPARENT_SLEEP_ROOT_PNG, background)) return;

  std::string selectedPath;
  selectRandomSleepFile(TRANSPARENT_SLEEP_DIR, TRANSPARENT_SLEEP_LEGACY_DIR, SleepRecentKind::Overlay, selectedPath);

  if (!selectedPath.empty() && renderSleepOverlayPath(selectedPath, background)) return;

  LOG_ERR("SLP", "No valid transparent sleep overlay found");
  if (drawing().cover) {
    // Show the plain cover.
    const Bitmap& cover = drawing().cover->bitmap;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (display.usesBandPath()) {
      if (!showSleepBitmapBands(renderer, cover, drawing().cover->path.c_str(), false, false))
        renderDefaultSleepScreen();
      return;
    }
#endif
    drawing().cover = nullptr;
    if (cover.rewindToData() == BmpReaderError::Ok) return renderBitmapSleepScreen(cover);
  }
  renderDefaultSleepScreen();
}

struct SleepBookCover {
  Epub& book;
  bool cropped;
  bool original;
  bool generated = false;

  static void convert(void* context, XpAppText href, void* protection) {
    auto& cover = *static_cast<SleepBookCover*>(context);
    cover.book.decryptor = freeink::content::takeReaderProtection(protection);
    const std::string item(reinterpret_cast<const char*>(href.data), href.len);
    cover.generated = cover.book.generateCoverBmp(cover.cropped, cover.original, &item);
    cover.book.decryptor.reset();
  }
};

namespace {
[[gnu::noinline]] bool findBookCover(std::string& coverBmpPath, const bool originalThresholds) {
  if (APP_STATE.openEpubPath.empty()) {
    return false;
  }

  const bool cropped = SETTINGS.sleepScreenCoverMode == CrossPointSettings::SLEEP_SCREEN_COVER_MODE::CROP;

  // Check if the current book is XTC, TXT, or EPUB
  if (FsHelpers::hasXtcExtension(APP_STATE.openEpubPath)) {
    // Handle XTC file
    Xtc lastXtc(APP_STATE.openEpubPath, "/.crosspoint");
    if (!lastXtc.load()) {
      LOG_ERR("SLP", "Failed to load last XTC");
      return false;
    }

    if (!lastXtc.generateCoverBmp()) {
      LOG_ERR("SLP", "Failed to generate XTC cover bmp");
      return false;
    }

    coverBmpPath = lastXtc.getCoverBmpPath();
  } else if (FsHelpers::hasReflowableBookExtension(APP_STATE.openEpubPath)) {
    Epub lastEpub(APP_STATE.openEpubPath, "/.crosspoint");
    SleepBookCover cover{lastEpub, cropped, originalThresholds};
    const auto text = [](const std::string& value) -> XpAppText {
      return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
    };
    if (!xp_app_sleep_book_load(text(lastEpub.getPath()), text(lastEpub.getCachePath()), &cover,
                                SleepBookCover::convert)) {
      LOG_ERR("SLP", "Failed to load last book");
      return false;
    }

    if (!cover.generated) {
      LOG_ERR("SLP", "Failed to generate cover bmp");
      return false;
    }

    coverBmpPath = lastEpub.getCoverBmpPath(cropped, originalThresholds);
  } else {
    return false;
  }

  return true;
}
}  // namespace

// An overlay can save state during drawing. Keep book decoding and bitmap drawing in separate stack frames.
bool SleepActivity::renderCoverSleepScreen(DetachedRows* background) {
  BookCoverInput input{{}, background};
  return findBookCover(input.path, useOriginalCoverThresholds(renderer)) && renderBookCoverFile(input);
}

[[gnu::noinline]] bool SleepActivity::renderBookCoverFile(const BookCoverInput& input) {
  const auto& coverBmpPath = input.path;
  HalFile file;
  if (Storage.openFileForRead("SLP", coverBmpPath, file)) {
    Bitmap bitmap(file);
    if (bitmap.parseHeaders() == BmpReaderError::Ok) {
      LOG_DBG("SLP", "Rendering sleep cover: %s", coverBmpPath.c_str());
      SleepCover cover{bitmap, coverBmpPath};
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
      if (display.usesBandPath()) {
        if (!drawing().plan.overlay_cover) {
          renderBlankSleepScreen();
          return showSleepBitmapBands(renderer, bitmap, coverBmpPath.c_str(), false, false);
        }
        // A valid opaque cover replaces the page even when its overlay is missing.
        if (input.background) input.background->reset();
        if (bitmap.hasGreyscale() && SETTINGS.sleepScreenCoverFilter == CrossPointSettings::NO_FILTER &&
            renderer.grayscaleCapabilities(sleepGrayscaleMode(renderer)).supported())
          cover.gray = &bitmap;
        drawing().cover = &cover;
        renderTransparentCustomSleepScreen();
        drawing().cover = nullptr;
        return true;
      }
#endif
      if (drawing().plan.overlay_cover) drawing().cover = &cover;
      renderBitmapSleepScreen(bitmap);
      drawing().cover = nullptr;
      return true;
    }
  }

  return false;
}

void SleepActivity::renderLastScreenSleepScreen() {
  if (!paintBootView(XP_UI_BOOT_MOON, XP_UI_NONE)) return;
  if (gpio.deviceIsX3())
    renderer.displayGrayscaleBase(HalDisplay::FAST_REFRESH);
  else
    renderer.displayBuffer(HalDisplay::FAST_REFRESH);
}

void SleepActivity::renderBlankSleepScreen() {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (display.usesBandPath()) {
    if (!paintBootView(XP_UI_BOOT_BLANK, XP_UI_HALF) && drawing().plan.route == XP_UI_SLEEP_BLANK)
      drawing().plan.route = XP_UI_SLEEP_DEFAULT;
    return;
  }
#endif
  if (paintBootView(XP_UI_BOOT_BLANK, XP_UI_NONE)) renderer.displayBuffer(kSleepClean);
}
