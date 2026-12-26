#pragma once

#include <GfxRenderer.h>
#include <xp_ui.h>

#include <memory>
#include <string>

#include "components/themes/BaseTheme.h"

namespace QrUtils {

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
