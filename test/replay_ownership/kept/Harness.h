// The shipping record and popup of the renderer, with stand-ins for the band painter.
#pragma once
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_app.h>
#include <xp_ffi.h>
#include <xp_ui.h>
#undef NDEBUG
#include <algorithm>
#include <cassert>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <map>
#include <optional>
#include <random>

// Every allocation of the shipping text is a nothrow new. The countdown refuses one of them.
static int refuseAt = -1, allocations = 0;
extern "C" bool permit() { return allocations++ != refuseAt; }
void* operator new(size_t size, const std::nothrow_t&) noexcept { return permit() ? malloc(size) : nullptr; }
void* operator new[](size_t size, const std::nothrow_t&) noexcept { return permit() ? malloc(size) : nullptr; }
void* operator new(size_t size) { return malloc(size); }
void operator delete(void* p) noexcept { free(p); }
void operator delete[](void* p) noexcept { free(p); }
void operator delete(void* p, size_t) noexcept { free(p); }
void operator delete[](void* p, size_t) noexcept { free(p); }

struct Rect {
  int x = 0, y = 0, width = 0, height = 0;
};
struct FontCacheManager {
  int released = 0;
  void releaseSdFontCaches() { ++released; }
} fonts;
static int refreshes, liveOrigins;
static bool installs = true;
class GfxRenderer {
 public:
  enum Orientation { Portrait, Landscape };
  mutable const PresentationSource* lastSource = nullptr;
  mutable PresentationSource directSource{};
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable Orientation angle = Portrait;
#include "publication.inc"
  Orientation getOrientation() const { return angle; }
  void setOrientation(Orientation value) { angle = value; }
  FontCacheManager* getFontCacheManager() const { return &fonts; }
  void displayBuffer() const { ++refreshes; }
} renderer;
struct {
  bool isInverted() const { return false; }
} display;
struct BaseTheme {
  static Rect popupBounds(GfxRenderer&, const char* text) { return {0, 0, int(strlen(text)), 20}; }
};
static bool esp_ptr_in_drom(const void*) { return false; }

// A picture is one number per byte. A popup adds one for each message.
struct Picture {
  uint8_t pixels[residentpanel::maxStride * DetachedRows::bandHeight]{};
  uint8_t number;
};
static const uint8_t* pictureBand(void* raw, int, int count) {
  auto& picture = *static_cast<Picture*>(raw);
  memset(picture.pixels, picture.number, count * residentpanel::stride());
  return picture.pixels;
}
static GfxRenderer::Orientation expectedAngle = GfxRenderer::Portrait;
static bool paints = true;
extern "C" bool lend(uint32_t number, PresentationSource::Use use, void* context, DetachedRows* out) {
  if (!paints) return false;
  static constexpr DetachedRows::Operations ops{pictureBand, [](void* p) { delete static_cast<Picture*>(p); }};
  DetachedRows rows;
  rows.adopt(new Picture{{}, uint8_t(number)}, ops);
  PresentationSource::deliver(rows, use, context, out);
  return true;
}

struct HeaderSample {
  uint8_t bytes[14];
};
struct SavedOptionDialog {
  static std::unique_ptr<SavedOptionDialog> capture(const OptionPopup&) {
    return makeUniqueNoThrow<SavedOptionDialog>();
  }
};
struct ListBandPresentation {
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  struct Popup {
    enum class Kind : uint8_t { Empty, Message, Progress, Options, ReaderDialog, SavedOptions };
    union {
      const char* message = nullptr;
      const OptionPopup* options;
      const Rect* progressBounds;
      const SavedOptionDialog* saved;
    };
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  struct Receipt {
    PresentationSource source{};
    HeaderSample status{};
    uint32_t pixelDigest = 0;
    uint16_t commands = 0;
    bool operationDigest : 1 = false;
    bool listWindows : 1 = false;
    mutable Popup popups[2];
    mutable uint32_t popupOrOutsideDigest = 0;
  };
  Picture picture{};
  bool (*paint)(void*, const XpGlyphTarget&) = nullptr;
  void* owner = nullptr;
  unsigned messages = 0;
  ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  void replay(const Receipt&) {}
  bool prepare(const XpUiPaint&, Freeze, bool) { return true; }
  bool reproducesOriginal() const { return true; }
  static bool deliver(std::unique_ptr<ListBandPresentation>, PresentationSource::Use, void*, DetachedRows*) {
    return false;
  }
  void accountUnderlay(size_t) {}
  bool prepareRaster(bool (*callback)(void*, const XpGlyphTarget&), void* context, void*, uint8_t*) {
    paint = callback;
    owner = context;
    return true;
  }
  bool prepareMessages(const Popup*, unsigned count) {
    messages = count;
    return true;
  }
  const uint8_t* preparedBand(int first, int rows) {
    XpGlyphTarget band{};
    band.buffer = picture.pixels;
    band.bufferLen = rows * residentpanel::stride();
    band.originY = first;
    band.rows = rows;
    if (!paint(owner, band)) return nullptr;
    for (size_t i = 0; i < band.bufferLen; ++i) picture.pixels[i] += messages;
    return picture.pixels;
  }
  bool install(bool) { return installs; }
  uint8_t* redrawRasterStrip() { return picture.pixels; }
  size_t planBytes() const { return 0; }
};
struct ResidentImageFrame {
  bool (*paint)(void*, const XpGlyphTarget&, uint8_t);
  void* context;
  ResidentImageFrame(GfxRenderer&, decltype(paint) paint, void* context) : paint(paint), context(context) {}
  bool install(bool) {
    Picture picture{};
    XpGlyphTarget band{};
    band.buffer = picture.pixels;
    band.rows = 1;
    return installs && paint(context, band, 0);
  }
};
#include "leaves.inc"
#include "list.inc"
#include "popup.inc"
