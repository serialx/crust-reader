#include <Bitmap.h>
#include <BitmapHelpers.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <xp_viewer_physical.h>

#include <algorithm>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "ViewerImagePresentation.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

struct ViewerBitmap {
  HalFile file;
  Bitmap source;
  ViewerBitmap(bool dither, bool original) : source(file, dither, original) {}
};
static_assert(sizeof(ViewerBitmap) <= 104 * sizeof(uintptr_t) && alignof(ViewerBitmap) <= alignof(uint64_t));

namespace {
constexpr char CUSTOM_SLEEP_ROOT_BMP[] = "/sleep.bmp";
constexpr char CUSTOM_SLEEP_TMP_BMP[] = "/sleep.bmp.tmp";
constexpr char JPEG_SLEEP_TMP_PXC[] = "/sleep.bmp.pxc.tmp";
constexpr size_t COPY_BUFFER_SIZE = 2048;
constexpr uint8_t GRAYSCALE_PALETTE[] = {0, 0, 0, 0, 85, 85, 85, 0, 170, 170, 170, 0, 255, 255, 255, 0};

// A viewer only needs the placement, never a second RenderConfig or cache path.
void fitImage(XpViewerSize* image, bool cover) {
  const int w = image->width, h = image->height;
  const int sw = renderer.getScreenWidth(), sh = renderer.getScreenHeight();
  if (cover && SETTINGS.sleepScreenCoverMode == CrossPointSettings::SLEEP_SCREEN_COVER_MODE::CROP &&
      (w > sw || h > sh)) {
    image->x = image->y = 0;
    image->width = sw;
    image->height = sh;
    const float ratio = float(w) / h, screen = float(sw) / sh;
    if (ratio > screen)
      image->cropX = 1.0f - screen / ratio;
    else
      image->cropY = 1.0f - ratio / screen;
    return;
  }
  const float scale = std::min(std::min(float(sw) / w, float(sh) / h), 1.0f);
  image->width = std::clamp(static_cast<int>(w * scale), 1, sw);
  image->height = std::clamp(static_cast<int>(h * scale), 1, sh);
  image->x = (sw - image->width) / 2;
  image->y = (sh - image->height) / 2;
}

bool overlaySleepMode() {
  const uint8_t mode = SETTINGS.sleepScreen;
  return mode == CrossPointSettings::SLEEP_SCREEN_MODE::TRANSPARENT_CUSTOM ||
         mode == CrossPointSettings::SLEEP_SCREEN_MODE::COVER_TRANSPARENT;
}
bool beginCover() {
  if (Storage.exists(JPEG_SLEEP_TMP_PXC) && !Storage.remove(JPEG_SLEEP_TMP_PXC)) {
    LOG_ERR("BMP", "Failed to remove previous sleep image pixels");
    return false;
  }
  return true;
}

bool publishCover(const XpViewerSize* size, bool* shortage, bool* keepBmpTemp) {
  HalFile input, output;
  if (!Storage.openFileForRead("BMP", JPEG_SLEEP_TMP_PXC, input)) return false;
  uint16_t width, height;
  if (input.read(&width, sizeof(width)) != sizeof(width) || input.read(&height, sizeof(height)) != sizeof(height) ||
      width != size->width || height != size->height) {
    LOG_ERR("BMP", "Invalid sleep image pixels");
    return false;
  }
  const size_t pixelRowBytes = (width + 3) / 4;
  const size_t bmpRowBytes = (width + 15) / 16 * 4;
  if (input.size() != 4 + pixelRowBytes * height) {
    LOG_ERR("BMP", "Incomplete sleep image pixels");
    return false;
  }
  auto row = makeUniqueNoThrow<uint8_t[]>(bmpRowBytes);
  if (!row) {
    *shortage = true;
    LOG_ERR("BMP", "OOM: sleep image row");
    return false;
  }
  if (!Storage.openFileForWrite("BMP", CUSTOM_SLEEP_TMP_BMP, output)) return false;
  BmpHeader header;
  createBmpHeader(&header, width, height, BmpRowOrder::TopDown);
  header.infoHeader.biBitCount = 2;
  header.infoHeader.biClrUsed = header.infoHeader.biClrImportant = 4;
  header.infoHeader.biSizeImage = bmpRowBytes * height;
  header.fileHeader.bfOffBits = sizeof(header) - sizeof(header.colors) + sizeof(GRAYSCALE_PALETTE);
  header.fileHeader.bfSize = header.fileHeader.bfOffBits + header.infoHeader.biSizeImage;
  if (output.write(&header, sizeof(header) - sizeof(header.colors)) != sizeof(header) - sizeof(header.colors) ||
      output.write(GRAYSCALE_PALETTE, sizeof(GRAYSCALE_PALETTE)) != sizeof(GRAYSCALE_PALETTE)) {
    LOG_ERR("BMP", "Failed to write sleep image header");
    return false;
  }
  for (int y = 0; y < height; ++y) {
    if (input.read(row.get(), pixelRowBytes) != pixelRowBytes || output.write(row.get(), bmpRowBytes) != bmpRowBytes) {
      LOG_ERR("BMP", "Failed to write sleep image row %d", y);
      return false;
    }
  }
  if (!output.close()) {
    LOG_ERR("BMP", "Failed to close sleep image");
    return false;
  }
  if (!Storage.replaceFile(CUSTOM_SLEEP_TMP_BMP, CUSTOM_SLEEP_ROOT_BMP)) {
    // ponytail: FAT replacement is not atomic; keep the complete temp for recovery.
    *keepBmpTemp = true;
    LOG_ERR("BMP", "Failed to publish sleep image");
    return false;
  }
  return true;
}

bool copyCover(const char* filePath, const char* destination, const char* tmp, bool* shortage) {
  bool success = false;
  auto buffer = makeUniqueNoThrow<uint8_t[]>(COPY_BUFFER_SIZE);
  if (!buffer) {
    *shortage = true;
    LOG_ERR("BMP", "OOM: sleep cover copy buffer");
  } else {
    // Copy beside the target and swap in only a complete image, so a failed
    // copy keeps the previous sleep cover instead of a truncated one.
    HalFile inFile, outFile;
    if (Storage.openFileForRead("BMP", filePath, inFile) && Storage.openFileForWrite("BMP", tmp, outFile)) {
      int bytesRead;
      success = true;
      while ((bytesRead = inFile.read(buffer.get(), COPY_BUFFER_SIZE)) > 0) {
        if (outFile.write(buffer.get(), static_cast<size_t>(bytesRead)) != static_cast<size_t>(bytesRead)) {
          success = false;
          break;
        }
      }
      if (bytesRead < 0) success = false;
      outFile.close();
      success = success && Storage.replaceFile(tmp, destination);
      if (!success) Storage.remove(tmp);
    }
  }
  return success;
}

uint8_t openBitmap(ViewerBitmap* out, const char* path, XpViewerSize* size, bool dither) {
  new (out) ViewerBitmap(dither, size->absolute && display.getController() == HalDisplay::Controller::SSD1677);
  if (!Storage.openFileForRead("BMP", path, out->file)) return 1;
  auto& source = out->source;
  const auto result = source.parseHeaders();
  if (result != BmpReaderError::Ok)
    return result == BmpReaderError::OomRowBuffer || result == BmpReaderError::OomDitherer ? 3 : 2;
  size->width = source.getWidth();
  size->height = source.getHeight();
  size->gray = source.hasGreyscale();
  return 0;
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
ViewerPage* pack(ViewerBitmap* file, const XpViewerSize* size, bool enable, bool* shortage) {
  using Packing = ViewerImagePresentation::Packing;
  const auto& s = *size;
  if (!file) {
    auto page = makeUniqueNoThrow<ViewerPage>(renderer, s.x, s.y, s.width, s.height, s.gray,
                                              s.gray ? Packing::TwoBit : Packing::Monochrome, s.absolute);
    if (page && page->allocate(true)) return page.release();
    *shortage = true;
    return nullptr;
  }
  auto& source = file->source;
  if (enable && source.setDithering(true) != BmpReaderError::Ok) {
    *shortage = true;
    return nullptr;
  }
  const ScopedCleanup cleanup{[&] {
    if (enable) source.setDithering(false);
  }};
  const int x = s.x, y = s.y;
  const PlacedSleepBitmap placement(source, renderer, x, y, 0, 0);
  const bool scaled = placement.width != source.getWidth() || placement.height != source.getHeight();

  const bool invertBitmap = display.isInverted();
  const auto packing = scaled && source.hasGreyscale() && !invertBitmap ? Packing::ScaledGray : Packing::TwoBit;
  auto page = makeUniqueNoThrow<ViewerPage>(renderer, x, y, placement.width, placement.height, source.hasGreyscale(),
                                            packing, s.absolute);
  if (!page || !page->allocate(true)) {
    *shortage = true;
    return {};
  }
  if (!(scaled ? page->readPlacedBitmap(source, placement) : page->readBitmap(source))) {
    *shortage = page->output.shortage;
    return {};
  }
  if (invertBitmap) page->flattenCover(true, 0, placement.height);
  return page.release();
}
#endif
}  // namespace

const XpViewerPhysical XP_VIEWER_PHYSICAL{
    overlaySleepMode,
    [] {
      int x, y;
      return mappedInputManager.wasScreenLongPress(x, y);
    },
    [] { SETTINGS.sleepScreen = CrossPointSettings::SLEEP_SCREEN_MODE::CUSTOM; },
    copyCover,
    beginCover,
    publishCover,
    [](bool keep) {
      Storage.remove(JPEG_SLEEP_TMP_PXC);
      if (!keep) Storage.remove(CUSTOM_SLEEP_TMP_BMP);
    },
    fitImage,
    openBitmap,
    [](ViewerBitmap* slot) { std::destroy_at(slot); },
    [](ViewerBitmap* slot) { return slot->source.rewindToData() == BmpReaderError::Ok; },
#if FREEINK_BAND_ONLY
    nullptr,
#else
    [](ViewerBitmap* slot, const XpViewerSize* s) {
      return renderer.drawBitmap(slot->source, s->x, s->y, renderer.getScreenWidth(), renderer.getScreenHeight(), 0, 0);
    },
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    pack,
    [](void* p, uint32_t op, const uint8_t* bytes, size_t len) {
      auto& out = static_cast<ViewerPage*>(p)->output;
      return out.io(out.context, op, bytes, len);
    },
    [](const ViewerPage* page) { return page->imageGeneration(); },
    [](ViewerPage* page) { delete page; },
    [](ViewerPage* page, const XpGlyphTarget* target, uint8_t pass) { return ViewerPage::raster(page, *target, pass); }
#else
    nullptr,
    nullptr,
    nullptr,
    nullptr,
    nullptr
#endif
};
