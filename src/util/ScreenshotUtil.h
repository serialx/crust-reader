#pragma once
#include <GfxRenderer.h>
#include <xp_app.h>

#include <cstddef>

class HalFile;

class ScreenshotUtil {
 public:
  static void takeScreenshot(GfxRenderer& renderer, const XpAppScreenshot& info);
  static bool saveFramebufferAsBmp(const char* filename, const uint8_t* framebuffer, int width, int height,
                                   GfxRenderer::Orientation orientation);

  static bool openScreenshot(const char* filename, HalFile& file);

 private:
  static void showBufferedFeedback(GfxRenderer& renderer);
  static void buildFilename(const XpAppScreenshot& info, char* buf, size_t bufSize);
};
