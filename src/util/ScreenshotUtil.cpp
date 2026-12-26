#include "ScreenshotUtil.h"

#include <Arduino.h>
#include <Logging.h>

#include <string>

#include "ScreenshotBands.h"

void ScreenshotUtil::withSource(GfxRenderer& renderer, const char* filename, bool bands, void* context,
                                XpScreenshotCapture capture) {
  screenshot::Source source{renderer, filename};
  bool complete = false;
  if (bands) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    source.presentation = renderer.displayedSource();
    if (source.presentation) {
      struct Visit {
        screenshot::Source& source;
        void* context;
        XpScreenshotCapture capture;
        bool& complete;
      } visit{source, context, capture, complete};
      source.presentation->withPresentationRows(
          [](void* raw, PresentationRows& rows) {
            auto& v = *static_cast<Visit*>(raw);
            v.source.rows = &rows;
            const auto& renderer = v.source.renderer;
            const XpScreenshotPixels pixels{&v.source,
                                            &rows,
                                            v.source.presentation,
                                            nullptr,
                                            screenshot::border(renderer),
                                            static_cast<uint16_t>(residentpanel::width()),
                                            static_cast<uint16_t>(residentpanel::height()),
                                            static_cast<uint8_t>(renderer.getOrientation())};
            v.complete = v.capture(v.context, &pixels);
            v.source.rows = nullptr;
          },
          &visit);
    }
#endif
  } else {
    const auto* fb = renderer.getFrameBuffer();
    if (!fb) {
      LOG_ERR("SCR", "Framebuffer not available");
      return;
    }
    const XpScreenshotPixels pixels{&source,
                                    nullptr,
                                    nullptr,
                                    fb,
                                    {},
                                    static_cast<uint16_t>(renderer.getDisplayWidth()),
                                    static_cast<uint16_t>(renderer.getDisplayHeight()),
                                    static_cast<uint8_t>(renderer.getOrientation())};
    complete = capture(context, &pixels);
  }
  if (!complete) LOG_ERR("SCR", "Failed to save screenshot");
}

bool ScreenshotUtil::openScreenshot(const char* filename, HalFile& file) {
  std::string path(filename);
  size_t last_slash = path.find_last_of('/');
  if (last_slash != std::string::npos) {
    std::string dir = path.substr(0, last_slash);
    if (!Storage.exists(dir.c_str())) {
      if (!Storage.mkdir(dir.c_str())) {
        return false;
      }
    }
  }

  if (!Storage.openFileForWrite("SCR", filename, file)) {
    LOG_ERR("SCR", "Failed to save screenshot");
    return false;
  }

  return true;
}

bool ScreenshotUtil::withFile(const void* raw, void* context, XpScreenshotEncode encode) {
  const auto& source = *static_cast<const screenshot::Source*>(raw);
  screenshot::File file;
  uint16_t chunkRows = 0;
  uint8_t *strip = nullptr, *rotated = nullptr;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (source.rows) {
    if (!file.prepare(source)) return false;
    chunkRows = file.chunkRows;
    strip = file.strip.get();
    rotated = file.rotated.get();
  }
#endif
  if (!openScreenshot(source.filename, file.handle)) return false;
  const bool written = encode(context, &file, chunkRows, strip, rotated);
  const bool closed = file.handle.close();
  // Only the resident path treats a close error as a failed capture.
  if (!written || (chunkRows && !closed)) {
    Storage.remove(source.filename);
    return false;
  }
  LOG_DBG("SCR", "Screenshot saved to %s", source.filename);
  return true;
}

bool ScreenshotUtil::write(void* raw, const uint8_t* bytes, size_t size) {
  return static_cast<screenshot::File*>(raw)->handle.write(bytes, size) == size;
}
