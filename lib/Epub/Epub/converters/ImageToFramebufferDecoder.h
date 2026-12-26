#pragma once
#include <HalStorage.h>

#include <cstdint>
#include <memory>
#include <string>

class GfxRenderer;

struct ImageDimensions {
  int16_t width;
  int16_t height;
};

// Receives the ordinary packed image stream during a synchronous viewer decode.
struct ResidentPixelOutput {
  void* context;
  bool (*io)(void*, uint32_t, const uint8_t*, size_t);
  mutable bool shortage = false;
};

struct RenderConfig {
  int x, y;
  int maxWidth, maxHeight;
  bool useDithering = true;
  bool useExactDimensions = false;  // If true, use maxWidth/maxHeight as exact output size (no recalculation)
  float sourceCropX = 0.0f;         // Fraction cropped equally from the left and right edges
  float sourceCropY = 0.0f;         // Fraction cropped equally from the top and bottom edges
  bool preserveAlpha = false;       // Skip transparent pixels instead of compositing them against white
  std::string cachePath;            // If non-empty, decoder will write pixel cache to this path
#if FREEINK_DEVICE_X3 && CONFIG_IDF_TARGET_ESP32C3
  const ResidentPixelOutput* resident = nullptr;
  bool* cacheOnlyShortage = nullptr;
#endif
  bool hasPixelOutput() const {
#if FREEINK_DEVICE_X3 && CONFIG_IDF_TARGET_ESP32C3
    if (resident) return true;
#endif
    return !cachePath.empty();
  }
};

// A decoder is one format tag. Keep the former allocation size so the
// first probe for each format makes exactly the same heap request.
class ImageToFramebufferDecoder final {
 public:
  enum class Format : uint8_t { Png, Jpeg, Gif };  // picture.rs
  alignas(void*) const Format format;
  explicit ImageToFramebufferDecoder(Format format) : format(format) {}

  bool decodeToFramebuffer(const std::string& path, GfxRenderer& renderer, const RenderConfig& config) const;
  bool getDimensions(const std::string& path, ImageDimensions& dims) const;
};
static_assert(alignof(ImageToFramebufferDecoder) == alignof(void*));
static_assert(sizeof(ImageToFramebufferDecoder) == sizeof(void*));
