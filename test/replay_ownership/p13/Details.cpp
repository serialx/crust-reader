// The Details raster adapter with fakes for the SDK, the card and the decoder.
#include <xp_app.h>
#include <xp_ui.h>

#include <cassert>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <span>
#include <string>
#include <vector>

#include "DetailsSurface.h"

extern "C" {
int deny = 0, attempts = 0, removed = 0, placeholders = 0;
bool brokenImage = false;
}
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(size_t count = 1) {
  if (++attempts == deny) return nullptr;
  if constexpr (std::is_array_v<T>)
    return std::unique_ptr<T>(new std::remove_extent_t<T>[count]);
  else
    return std::make_unique<T>();
}
#define LOG_ERR(...) (void)0

struct Page {
  std::span<const uint8_t> sourceBytes() const { return {reinterpret_cast<const uint8_t*>("body"), 4}; }
};
struct PageOwner {
  Page page;
  const Page* operator->() const { return &page; }
};
using HtmlPages = std::vector<PageOwner>;
struct {
  bool exists(const char* path) { return !strcmp(path, "/public.png"); }
  void remove(const char* path) {
    assert(exists(path));
    ++removed;
  }
} Storage;
struct Rect {
  int x, y, w, h;
};
// The screen has the coordinates of the panel, with rows of 99 bytes.
struct GfxRenderer {
  uint8_t* plane = nullptr;
  int top = 0;
  bool physicalBounds(XpUiRect r, int& x0, int& y0, int& x1, int& y1) const {
    x0 = r.x, y0 = r.y, x1 = r.x + r.w - 1, y1 = r.y + r.h - 1;
    return true;
  }
  int getDisplayWidthBytes() const { return 99; }
  int getRenderMode() const { return 0; }
  bool grayPlanesAreAbsolute() const { return false; }
  struct PreparedPlane {
    GfxRenderer& r;
    PreparedPlane(GfxRenderer& r, uint8_t* data, int top, int, int, bool) : r(r) { r.plane = data, r.top = top; }
    ~PreparedPlane() { r.plane = nullptr; }
  };
} renderer;
struct MappedInputManager {
} mappedInputManager;
struct {
  void drawCoverPlaceholder(GfxRenderer&, Rect) { ++placeholders; }
} GUI;
struct RenderConfig {
  int x, y, w, h;
};
// Each byte of the picture has the number of its row.
struct Decoder {
  bool decodeToFramebuffer(const std::string& path, GfxRenderer& r, RenderConfig& c) {
    assert(path == "/public.png" && r.plane);
    for (int y = c.y; y < c.y + c.h; ++y)
      for (int x = c.x / 8; x <= (c.x + c.w - 1) / 8; ++x) r.plane[(y - r.top) * 99 + x] = y;
    return !brokenImage;
  }
} decoder;
struct ImageDecoderFactory {
  static Decoder* getDecoder(const std::string&) { return &decoder; }
};
#include "surface.inc"

extern "C" uint8_t* xp_card_zeroed(size_t n) {
  auto p = makeUniqueNoThrow<uint8_t[]>(n);
  if (p) memset(p.get(), 0, n);
  return p.release();
}
extern "C" void xp_card_free(uint8_t* p) { delete[] p; }
extern "C" bool xp_card_exists(const char* path) { return Storage.exists(path); }
extern "C" bool xp_card_remove(const char* path) {
  Storage.remove(path);
  return true;
}
