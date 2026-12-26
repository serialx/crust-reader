#include "ImageDecoderFactory.h"

#include <Logging.h>
#include <Memory.h>
#include <xp_book.h>

#include "ImagePipeline.h"

namespace {
using Format = ImageToFramebufferDecoder::Format;
// xp_book_image_decoder returns 1..3 in book order, not the renderer order.
constexpr Format formats[] = {Format::Jpeg, Format::Png, Format::Gif};
std::unique_ptr<ImageToFramebufferDecoder> decoders[std::size(formats)];
}  // namespace

ImageToFramebufferDecoder* ImageDecoderFactory::getDecoder(const std::string& imagePath) {
  const auto kind = xp_book_image_decoder(imagePath.data(), imagePath.size());
  if (!kind || kind > std::size(formats)) {
    LOG_ERR("DEC", "No decoder found for image: %s", imagePath.c_str());
    return nullptr;
  }
  auto& decoder = decoders[kind - 1];
  if (decoder) return decoder.get();

  // Only GIF used nothrow new and logged a refused allocation. Preserve
  // the ordinary operator new used by JPEG and PNG, including on failure.
  const auto format = formats[kind - 1];
  if (format == Format::Gif) {
    decoder = makeUniqueNoThrow<ImageToFramebufferDecoder>(format);
    if (!decoder) LOG_ERR("DEC", "OOM: GIF decoder");
  } else {
    decoder = std::make_unique<ImageToFramebufferDecoder>(format);
  }
  return decoder.get();
}

bool ImageDecoderFactory::isFormatSupported(const std::string& imagePath) { return getDecoder(imagePath) != nullptr; }

bool ImageToFramebufferDecoder::getDimensions(const std::string& path, ImageDimensions& out) const {
  return xp_picture_dimensions(path.c_str(), path.size(), static_cast<uint8_t>(format), &out.width, &out.height);
}

bool ImageToFramebufferDecoder::decodeToFramebuffer(const std::string& path, GfxRenderer& renderer,
                                                    const RenderConfig& config) const {
  switch (format) {
    case Format::Png:
      LOG_DBG("PNG", "Decoding PNG: %s", path.c_str());
      break;
    case Format::Gif:
      LOG_DBG("GIF", "Decoding GIF: %s", path.c_str());
      break;
    case Format::Jpeg:
      break;  // The JPEG path reports its own start.
  }
  bool written;
  return renderPicture(path, renderer, config, static_cast<uint8_t>(format), written);
}
