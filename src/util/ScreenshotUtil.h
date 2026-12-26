#pragma once
#include <GfxRenderer.h>
#include <xp_app.h>

class HalFile;

class ScreenshotUtil {
 public:
  static void withSource(GfxRenderer& renderer, const char* filename, bool bands, void* context,
                         XpScreenshotCapture capture);
  static bool withFile(const void* source, void* context, XpScreenshotEncode encode);
  static bool write(void* file, const uint8_t* bytes, size_t size);
  static bool paint(void* rows, uint8_t* strip, uint16_t first, uint16_t count);
#if !FREEINK_BAND_ONLY
  static bool withFeedback(void* source, void* context, XpScreenshotFlash flash);
  static void restore(void* frame);
#endif

  static bool openScreenshot(const char* filename, HalFile& file);
};
