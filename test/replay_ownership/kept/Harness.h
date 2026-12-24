// The shipping record of the renderer and the shipping popup layer, with stand-ins for the band painter.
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
struct BaseTheme {
  static Rect popupBounds(GfxRenderer&, const char* text) { return {0, 0, int(strlen(text)), 20}; }
};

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
  uint16_t values[7];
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
  ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  void replay(const Receipt&) {}
  bool prepare(const XpUiPaint&, Freeze, bool) { return true; }
  bool reproducesOriginal() const { return true; }
  static bool deliver(std::unique_ptr<ListBandPresentation>, PresentationSource::Use, void*, DetachedRows*) {
    return false;
  }
};
#include "leaves.inc"
// p34 checks the owner of this redraw, app/scene/shown.rs.
extern "C" bool xp_screen_redraw(const PresentationSource* source) {
  bool done = false;
  source->withPresentationRows(
      [](void* out, PresentationRows& rows) {
        *static_cast<bool*>(out) = rows.paintRows(Picture{}.pixels, 0, 1) && installs;
      },
      &done);
  if (!done) return false;
  renderer.displayBuffer();
  xp_native_source_publish(source);
  return true;
}
#include "list.inc"
#include "popup.inc"

// What the popup layer (popup/layer.rs) asks of this world. A label adds one to every byte.
struct XpUiPlan {
  bool clear;
  uint32_t drawn;
};
extern "C" {
bool xp_ui_plan_replay(const XpUiPlan* plan, const XpGlyphTarget* band) {
  for (uint32_t i = 0; i < band->bufferLen; ++i) band->buffer[i] += plan->drawn;
  return true;
}
size_t xp_ui_plan_bytes(const XpUiPlan*) { return 0; }
void layer_draw(XpUiPlan* plan, uint8_t, const void*, int16_t) { ++plan->drawn; }
bool layer_flash(const uint8_t*) { return false; }
void layer_bounds(const char* text, int32_t* out) {
  const Rect box = BaseTheme::popupBounds(renderer, text);
  out[0] = box.x, out[1] = box.y, out[2] = box.width, out[3] = box.height;
}
void layer_target(XpGlyphTarget* out) {
  *out = {};
  out->width = residentpanel::width();
  out->height = residentpanel::height();
  out->stride = residentpanel::stride();
  out->orientation = renderer.angle;
}
void layer_turn(uint8_t angle) { renderer.angle = static_cast<GfxRenderer::Orientation>(angle); }
bool layer_inverted() { return false; }
uint32_t layer_generation() { return 1; }
void layer_release_fonts() { fonts.releaseSdFontCaches(); }
void layer_detach(void*) {}
void layer_log(const char*, size_t) {}
int32_t layer_held() { return 1; }
void* layer_lock() { abort(); }
void layer_unlock(void*) { abort(); }
void* layer_renderer() { return &renderer; }
void layer_clear();
bool xp_popup_submit(const PopupRequest*, const PresentationSource*, bool canvas);
const PresentationSource* xp_native_sleep_displayed() { return renderer.displayedSource(); }
bool xp_native_screen_replace_pending(XpDisplaySource*) { return installs; }
void freeink_x3_abandon_band() { abort(); }
void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
// No list lends its frame here. popup/Sources.cpp has the shipping list.
bool xp_native_list_frame(XpListFrame step, void* rows, PresentationSource::Use, void*) {
  return step == XpListFrame::Finish && *static_cast<DetachedRows*>(rows);
}
}
static bool presentTransientPopup(GfxRenderer&, const PopupRequest& request) {
  return xp_popup_submit(&request, nullptr, true);
}
// The popup layer on the panel, or null.
[[maybe_unused]] static const OwnedPresentation* shownPopup() {
  const auto* shown = OwnedPresentation::from(renderer.displayedSource());
  return shown && shown->isOverlay() ? shown : nullptr;
}
