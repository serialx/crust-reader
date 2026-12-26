#pragma once

#include <GfxRenderer.h>
#include <HalStorage.h>
#include <Logging.h>
#include <xp_ffi.h>
#include <xp_page_paint.h>

#include "ImageDiagnostics.h"
#include "ImageToFramebufferDecoder.h"

static_assert(GfxRenderer::BW == 0 && GfxRenderer::GRAYSCALE_LSB == 1 && GfxRenderer::GRAYSCALE_MSB == 2,
              "Render modes must match XpImageTarget");
static_assert(GfxRenderer::Portrait == 0 && GfxRenderer::LandscapeClockwise == 1 &&
                  GfxRenderer::PortraitInverted == 2 && GfxRenderer::LandscapeCounterClockwise == 3,
              "Orientations must match XpImageTarget");

inline XpImageTarget imageWriteTarget(GfxRenderer& renderer) {
  XpImageTarget target{};
  target.data = renderer.getWriteTarget();
  target.origin = renderer.getWriteOriginY();
  target.rows = renderer.getWriteRows();
  target.mode = renderer.getRenderMode();
  target.absolute = renderer.grayPlanesAreAbsolute();
  target.stride = renderer.getDisplayWidthBytes();
  target.width = renderer.getDisplayWidth();
  target.height = renderer.getDisplayHeight();
  target.orientation = renderer.getOrientation();
  target.len = static_cast<size_t>(target.stride) * target.rows;
  return target;
}

extern "C" bool xp_picture_dimensions(const char*, size_t, uint8_t, int16_t*, int16_t*);
extern "C" bool xp_picture_render(const char*, size_t, const char*, const XpPageTarget*, const XpImageConfig*, bool*);

inline bool renderPicture(const std::string& path, GfxRenderer& renderer, const RenderConfig& config, uint8_t kind,
                          bool& written) {
  const XpImageConfig options{config.x,
                              config.y,
                              config.maxWidth,
                              config.maxHeight,
                              renderer.getScreenWidth(),
                              renderer.getScreenHeight(),
                              config.sourceCropX,
                              config.sourceCropY,
                              config.useExactDimensions,
                              config.useDithering,
                              config.preserveAlpha,
                              kind};
  XpPageTarget target{};
  auto& plane = target.glyphs;
  const auto t = imageWriteTarget(renderer);
  plane.buffer = t.data;
  plane.bufferLen = t.len;
  plane.originY = t.origin;
  plane.rows = t.rows;
  plane.stride = t.stride;
  plane.width = t.width;
  plane.height = t.height;
  plane.orientation = t.orientation;
  plane.plane = t.mode;
  plane.absolute = t.absolute;
  return xp_picture_render(path.c_str(), path.size(), config.cachePath.c_str(), &target, &options, &written);
}
