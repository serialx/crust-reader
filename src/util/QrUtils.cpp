#include "QrUtils.h"

#include <Memory.h>
#include <qrcode.h>
#include <xp_ffi.h>

#include "Logging.h"
namespace {
bool encode(void* context, const uint8_t* text, size_t len, uint8_t version, uint8_t* modules) {
  const auto sizes = qrcode_getScratchSizes(version, ECC_LOW);
  const size_t bytes = sizes.codewords + sizes.functionGrid + sizes.errorCorrection;
  const auto scratch = makeUniqueNoThrow<uint8_t[]>(bytes);
  if (!scratch) {
    if (context) *static_cast<bool*>(context) = true;
    LOG_ERR("QR", "Failed to allocate QR scratch (%u bytes)", static_cast<unsigned>(bytes));
    return false;
  }
  QRCode code;
  return qrcode_initBytes(&code, modules, version, ECC_LOW, const_cast<uint8_t*>(text), static_cast<uint16_t>(len),
                          scratch.get(), scratch.get() + sizes.codewords,
                          scratch.get() + sizes.codewords + sizes.functionGrid) == 0;
}
// cppcheck-suppress constParameterCallback // The Rust C ABI requires a mutable void context.
void draw(void* context, int32_t x, int32_t y, int32_t size) {
  static_cast<const GfxRenderer*>(context)->fillRect(x, y, size, size, true);
}
}  // namespace
bool QrUtils::encodeModules(const uint8_t* text, size_t length, uint8_t version, uint8_t* bitmap, size_t bytes) {
  if (!bitmap) {
    LOG_ERR("QR", "Failed to allocate QR bitmap (%u bytes)", static_cast<unsigned>(bytes));
    return false;
  }
  if (version < 1 || version > 40 || bytes < qrcode_getBufferSize(version)) return false;
  bool scratchAllocationFailed = false;
  if (encode(&scratchAllocationFailed, text, length, version, bitmap)) return true;
  if (!scratchAllocationFailed) LOG_ERR("QR", "Text too large for QR Code version %d", version);
  return false;
}
bool QrUtils::encodeQrBitmap(const std::string& text, uint8_t* bitmap, size_t capacity, uint8_t& modules) {
  return xp_assets_qr_bitmap(reinterpret_cast<const uint8_t*>(text.data()), text.size(), bitmap, capacity, &modules,
                             nullptr, encode);
}
namespace {
bool prepareQr(const uint8_t* text, size_t textLength, std::unique_ptr<uint8_t[]>& bitmap, size_t& bytes,
               uint8_t& size) {
  uint8_t version = 0;
  size_t length = 0;
  bytes = xp_assets_qr_plan(text, textLength, &version, &length);
  bitmap = makeUniqueNoThrow<uint8_t[]>(bytes);
  if (!bitmap) {
    LOG_ERR("QR", "Failed to allocate QR bitmap (%u bytes)", static_cast<unsigned>(bytes));
    return false;
  }
  bool scratchAllocationFailed = false;
  if (!xp_assets_qr_bitmap(text, textLength, bitmap.get(), bytes, &size, &scratchAllocationFailed, encode)) {
    if (!scratchAllocationFailed) LOG_ERR("QR", "Text too large for QR Code version %d", version);
    return false;
  }
  return true;
}
}  // namespace
void QrUtils::drawQrCode(const XpGlyphTarget* target, XpUiRect bounds, const std::string& text) {
  std::unique_ptr<uint8_t[]> bitmap;
  size_t bytes = 0;
  uint8_t size = 0;
  if (prepareQr(reinterpret_cast<const uint8_t*>(text.data()), text.size(), bitmap, bytes, size))
    xp_assets_qr_band(target, bitmap.get(), bytes, size, bounds.x, bounds.y, bounds.w, bounds.h);
}
void QrUtils::drawQrCode(const GfxRenderer& renderer, const Rect& bounds, const std::string& text) {
  drawQrBytes(renderer, bounds, reinterpret_cast<const uint8_t*>(text.data()), text.size());
}
void QrUtils::drawQrBytes(const GfxRenderer& renderer, const Rect& bounds, const uint8_t* text, size_t textLength) {
  std::unique_ptr<uint8_t[]> bitmap;
  size_t bytes = 0;
  uint8_t size = 0;
  if (!prepareQr(text, textLength, bitmap, bytes, size)) return;
  xp_assets_qr_draw(bitmap.get(), bytes, size, bounds.x, bounds.y, bounds.width, bounds.height,
                    const_cast<GfxRenderer*>(&renderer), draw);
}

#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
#include "components/ListBandPresentation.h"

bool QrUtils::makeModules(const uint8_t* data, size_t count, std::unique_ptr<uint8_t[]>& bits, size_t& bytes,
                          uint8_t& modules) {
  uint8_t version = 0;
  size_t length = 0;
  bytes = xp_assets_qr_plan(data, count, &version, &length);
  bits = makeUniqueNoThrow<uint8_t[]>(bytes);
  return bits && xp_assets_qr_bitmap(data, count, bits.get(), bytes, &modules, nullptr, encode);
}

bool QrUtils::freeze(ListBandPresentation& presentation, GfxRenderer&, const uint8_t* data, size_t count,
                     const XpUiCommand& command, XpUiRect clip) {
  std::unique_ptr<uint8_t[]> bits;
  size_t bytes = 0;
  uint8_t modules = 0;
  return QrUtils::makeModules(data, count, bits, bytes, modules) &&
         presentation.qrModules(command.rect, clip, bits.get(), bytes, modules);
}
bool QrUtils::freezeForReplay(ListBandPresentation& frame, GfxRenderer& renderer, const uint8_t* data, size_t size,
                              const XpUiCommand& command, XpUiRect clip) {
  return freeze(frame, renderer, data, size, command, clip);
}
#endif
