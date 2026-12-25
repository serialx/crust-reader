#pragma once
// The panel facts that a page reads.
#include <Bitmap.h>
#include <xp_ffi.h>

struct HalDisplay {
  enum class GrayscaleMode { Absolute };
  bool inverted = false;
  bool isInverted() const { return inverted; }
};
inline HalDisplay display;

struct GfxRenderer {
  enum RenderMode { BW };
  struct Capabilities {
    bool supported() const { return false; }
  };
  XpGlyphTarget target{};
  int getWriteRows() const { return target.rows; }
  int getWriteOriginY() const { return target.originY; }
  int getRenderMode() const { return target.plane; }
  bool grayPlanesAreAbsolute() const { return target.absolute; }
  int getDisplayWidth() const { return target.width; }
  int getDisplayHeight() const { return target.height; }
  int getScreenWidth() const { return target.orientation & 1 ? target.width : target.height; }
  int getScreenHeight() const { return target.orientation & 1 ? target.height : target.width; }
  int getOrientation() const { return target.orientation; }
  Capabilities grayscaleCapabilities(HalDisplay::GrayscaleMode) const { return {}; }
};
inline GfxRenderer renderer;

namespace residentpanel {
inline int width() { return renderer.target.width; }
inline int height() { return renderer.target.height; }
}  // namespace residentpanel
