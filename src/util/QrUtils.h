#pragma once

#include <GfxRenderer.h>
#include <xp_ui.h>

#include <memory>
#include <string>

#include "components/themes/BaseTheme.h"

class ListBandPresentation;
namespace QrUtils {
#if (FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3) || defined(XP_HOME_BAND_TEST)
bool makeModules(const uint8_t* data, size_t size, std::unique_ptr<uint8_t[]>& bits, size_t& bytes, uint8_t& modules);
bool freeze(ListBandPresentation& presentation, GfxRenderer& renderer, const uint8_t* data, size_t size,
            const XpUiCommand& command, XpUiRect clip);
bool freezeForReplay(ListBandPresentation&, GfxRenderer&, const uint8_t*, size_t, const XpUiCommand&, XpUiRect);
inline bool freeze(ListBandPresentation& presentation, GfxRenderer& renderer, const char* text,
                   const XpUiCommand& command, XpUiRect clip) {
  return freeze(presentation, renderer, reinterpret_cast<const uint8_t*>(text), strlen(text), command, clip);
}
#endif

// The caller plans the version and lends packed output or null on allocation failure.
bool encodeModules(const uint8_t* text, size_t length, uint8_t version, uint8_t* bitmap, size_t bytes);

// Caller owns the packed row-major bitmap; no allocation.
// With a non-null bitmap, modules is zero on failure.
bool encodeQrBitmap(const std::string& text, uint8_t* bitmap, size_t capacity, uint8_t& modules);

// Renders a QR code with the given text payload within the specified bounding box.
void drawQrCode(const XpGlyphTarget*, XpUiRect, const std::string&);
void drawQrCode(const GfxRenderer& renderer, const Rect& bounds, const std::string& textPayload);

// Borrows payload only for this call; allocates only the existing QR bitmap.
void drawQrBytes(const GfxRenderer& renderer, const Rect& bounds, const uint8_t* bytes, size_t length);

}  // namespace QrUtils
