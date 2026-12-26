// The framebuffer entry points from 7f1cb9ca5. JPEGDEC is shared with
// the current selector. The separate PNG sleep overlay is not used here.
#include "ImagePipeline.h"
#include "JpegToFramebufferConverter.h"
#include "PngToFramebufferConverter.h"

bool JpegToFramebufferConverter::getDimensionsStatic(const std::string& path, ImageDimensions& out) {
  return xp_picture_dimensions(path.c_str(), path.size(), 1, &out.width, &out.height);
}

bool JpegToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                     const RenderConfig& config) {
  bool written;
  return decodeToFramebuffer(path, renderer, config, written);
}

bool JpegToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                     const RenderConfig& config, bool& written) {
  return renderPicture(path, renderer, config, 1, written);
}

bool PngToFramebufferConverter::getDimensionsStatic(const std::string& path, ImageDimensions& out) {
  return xp_picture_dimensions(path.c_str(), path.size(), 0, &out.width, &out.height);
}

bool PngToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                    const RenderConfig& config) {
  bool written;
  LOG_DBG("PNG", "Decoding PNG: %s", path.c_str());
  return renderPicture(path, renderer, config, 0, written);
}
