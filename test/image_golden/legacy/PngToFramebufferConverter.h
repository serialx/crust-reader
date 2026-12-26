#pragma once

#include <HalStorage.h>
#include <xp_ffi.h>

#include "ImageToFramebufferDecoder.h"

class PngToFramebufferConverter final : public ImageToFramebufferDecoder {
 public:
  static bool getDimensionsStatic(const std::string& imagePath, ImageDimensions& out);

  bool decodeToFramebuffer(const std::string& imagePath, GfxRenderer& renderer, const RenderConfig& config) override;

  static void* lendOverlay(GfxRenderer& renderer, HalFile* file, XpPngServices* out);

  bool getDimensions(const std::string& imagePath, ImageDimensions& dims) const override {
    return getDimensionsStatic(imagePath, dims);
  }

  const char* getFormatName() const override { return "PNG"; }
};