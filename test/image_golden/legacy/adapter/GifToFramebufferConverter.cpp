#include "GifToFramebufferConverter.h"

#include "ImagePipeline.h"

bool GifToFramebufferConverter::getDimensionsStatic(const std::string& path, ImageDimensions& out) {
  return xp_picture_dimensions(path.c_str(), path.size(), 2, &out.width, &out.height);
}

bool GifToFramebufferConverter::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                    const RenderConfig& config) {
  bool written;
  LOG_DBG("GIF", "Decoding GIF: %s", path.c_str());
  return renderPicture(path, renderer, config, 2, written);
}
