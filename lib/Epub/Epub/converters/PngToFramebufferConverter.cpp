#include "PngToFramebufferConverter.h"

#include <FsHelpers.h>
#include <GfxRenderer.h>
#include <HalStorage.h>
#include <Logging.h>
#include <PngDiagnostics.h>
#include <xp_ffi.h>

#include <new>

#include "ImagePipeline.h"

namespace {
struct Context {
  HalFile input;
  HalFile cache;
  GfxRenderer& renderer;
  const RenderConfig& config;
  const char* path;
  uint32_t lastYieldMs = 0;
  uint32_t decodeStart = 0;
  uint8_t color = 0, depth = 0;
};

size_t readFile(void* context, uint32_t offset, uint8_t* bytes, size_t length) {
  auto& file = *static_cast<HalFile*>(context);
  if (file.position() != offset && !file.seek(offset)) return 0;
  const int count = file.read(bytes, length);
  return count > 0 ? static_cast<size_t>(count) : 0;
}
size_t read(void* context, uint32_t offset, uint8_t* bytes, size_t length) {
  auto& self = *static_cast<Context*>(context);
  return readFile(&self.input, offset, bytes, length);
}
void target(void* context, XpImageTarget* output) {
  auto& self = *static_cast<Context*>(context);
  *output = imageWriteTarget(self.renderer);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (self.config.resident) {
    output->rows = 0;
    output->len = 0;
  }
#endif
}
void progress(void* context) {
  ImageToFramebufferDecoder::yieldDuringDecode(static_cast<Context*>(context)->lastYieldMs);
}
void diagnostic(void* raw, uint32_t event, uint32_t a, uint32_t b, uint32_t c, uint32_t d) {
  auto& self = *static_cast<Context*>(raw);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (self.config.resident && (event == XP_PNG_DIAG_DecoderAlloc || event == XP_IMAGE_DIAG_CacheAllocation ||
                               event == XP_IMAGE_DIAG_RowAllocation))
    self.config.resident->shortage = true;
#endif
  if (event >= XP_IMAGE_DIAG_CacheBand && event <= XP_IMAGE_DIAG_JpegSummary) {
    logImageDiagnostic(event, a, b, c, d, self.config.cachePath.c_str(), self.path, self.color, self.depth);
    return;
  }
  if (event == XP_PNG_DIAG_FrameFormat) {
    self.color = a;
    self.depth = b;
    return;
  }
  if (event == XP_PNG_DIAG_DecodeStart) {
#if defined(ENABLE_SERIAL_LOG) && LOG_LEVEL >= 2
    self.decodeStart = millis();
#endif
    return;
  }
  if (event == XP_PNG_DIAG_DecodeComplete) {
    LOG_DBG("PNG", "PNG decoding complete - render time: %lu ms",
            static_cast<unsigned long>(millis() - self.decodeStart));
    return;
  }
  logPngDiagnostic(event, a, b, c, d, self.config.maxWidth, self.config.maxHeight, self.path);
}
enum class Operation : uint32_t { Open, Write, Close, Abort };
bool write(void* context, uint32_t operation, const uint8_t* bytes, size_t length) {
  auto& self = *static_cast<Context*>(context);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (self.config.resident) return self.config.resident->io(self.config.resident->context, operation, bytes, length);
#endif
  switch (static_cast<Operation>(operation)) {
    case Operation::Open:
      return Storage.openFileForWrite("IMG", self.config.cachePath, self.cache);
    case Operation::Write:
      return self.cache.write(bytes, length) == length;
    case Operation::Close:
      return self.cache.close();
    case Operation::Abort:
      if (self.cache.isOpen()) self.cache.close();
      Storage.remove(self.config.cachePath.c_str());
      return true;
  }
  return false;
}
}  // namespace

namespace {
XpPngServices pngServices(Context& context) {
  return {&context, read, target, write, progress, static_cast<uint32_t>(context.input.size()), diagnostic};
}

struct OverlayInput {
  RenderConfig config{};
  Context context;
  OverlayInput(GfxRenderer& renderer, HalFile& file) : context{std::move(file), {}, renderer, config, "", millis()} {
    config.maxWidth = renderer.getScreenWidth();
    config.maxHeight = renderer.getScreenHeight();
  }
};

}  // namespace

// The same decoder services are borrowed for one sleep probe or one pass.
// The input remains open until the Rust file owner releases this loan.
void* PngToFramebufferConverter::lendOverlay(GfxRenderer& renderer, HalFile* file, XpPngServices* out) {
  if (file->size() > UINT32_MAX) return nullptr;
  auto* input = new (std::nothrow) OverlayInput(renderer, *file);
  if (input) *out = pngServices(input->context);
  return input;
}

extern "C" void xp_native_sleep_png_drop(void* raw, HalFile* file) {
  auto* input = static_cast<OverlayInput*>(raw);
  *file = std::move(input->context.input);
  delete input;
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
