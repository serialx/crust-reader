#pragma once

// One scripted world under the shipping viewer files. It serves the headers they include.
// Every physical call is traced, so two runs with equal traces did the same work in the same order.
// p24 compiles it with VIEWER_PASSES: the shipping list frame, another panel reader and its own cases.
#include <BoardConfig.h>
#include <Memory.h>
#include <PresentationSource.h>
#include <xp_display.h>
#include <xp_font_registry.h>
#include <xp_page_paint.h>
#include <xp_ui.h>

#include <algorithm>
#include <array>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

#define CHECK(expr)                                      \
  do {                                                   \
    if (!(expr)) {                                       \
      std::fprintf(stderr, "%d: %s\n", __LINE__, #expr); \
      std::abort();                                      \
    }                                                    \
  } while (false)

inline std::ostringstream trace;
inline uint32_t hash(uint32_t seed, uint32_t value) {
  value = (seed ^ value) * 2654435761u;
  return value ^ value >> 15;
}

// Which physical step fails. A count is the call number, from 1.
struct Script {
  uint32_t deny = 0;     // first refused allocation
  uint32_t denials = 1;  // refused allocations from there
  uint32_t decode = 0;   // file read or decode
  uint32_t decodes = 1;
  uint32_t code = 1;    // its result: 1 I/O, 2 shortage
  uint32_t hints = 0;   // hint masks
  uint32_t raster = 0;  // image rows
  uint32_t popup = 0;   // popup rows
  uint32_t popups = 1;
  uint32_t install = 0;  // display source
  uint32_t frame = 0;    // composed frame of row 24
  uint32_t orientation = 0;
  uint32_t rewrite = 0;  // files replaced on the card
  bool inverted = false;
  uint32_t feed = 0;  // row 24: one odd panel request
};
inline Script script;
struct Counts {
  uint32_t deny, decode, hints, raster, popup, install, frame, upload, measure;
};
inline Counts counts;
// The size to record for the next allocation, when the host size depends on the C++ ABI.
inline size_t recorded = 0;
inline bool fails(uint32_t& count, uint32_t at, uint32_t length = 1) {
  ++count;
  return at && count >= at && count < at + length;
}
inline void play(const Script& next) {
  script = next;
  counts = {};
}

struct Display {
  enum RefreshMode { FULL_REFRESH, HALF_REFRESH, FAST_REFRESH };
  struct DeferredBaseline;
  XpDisplaySource* source = nullptr;
  bool usesBandPath() const { return true; }
  bool isInverted() const { return script.inverted; }
  bool setResidentTextSource(XpDisplaySource* next, bool = false) {
    if (next && fails(counts.install, script.install)) return false;
    trace << (next ? " install" : " detach");
    source = next;
    return true;
  }
  void abandonResidentText() { trace << " abandon"; }
};
using HalDisplay = Display;
inline Display display;

// The publication rules come from GfxRenderer.h.
class GfxRenderer {
  mutable const PresentationSource* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable PresentationSource directSource{};

 public:
#include "publication.inc"
#ifdef VIEWER_PASSES
#include "Renderer.inc"
#endif
  bool direct(const PresentationSource* source) const { return source == &directSource; }
  void pageTarget(XpPageTarget& out, bool scanning) const {
    CHECK(!scanning);
    trace << " target " << script.orientation;
    out = {};
    static uint8_t frame;
    // Values a band must replace, and values it must keep.
    out.glyphs = {&frame,
                  uint32_t(residentpanel::stride() * residentpanel::height()),
                  residentpanel::width(),
                  residentpanel::height(),
                  residentpanel::stride(),
                  0,
                  residentpanel::height(),
                  {3, 5, 700, 400},
                  uint8_t(script.orientation),
                  0,
                  1,
                  0,
                  0};
  }
};
extern GfxRenderer renderer;

using ViewerRows = decltype(&xp_viewer_packed_rows);
struct ViewerPage {
  static inline int live = 0;
  ViewerRows rows = nullptr;
  uint32_t content = 0, orientation = script.orientation, mask = 0;
  bool complete = false;
  ViewerPage() { ++live; }
  ~ViewerPage() {
    trace << " drop-image";
    --live;
  }
  bool captureHints(ViewerRows next, uint8_t flags, bool mono) {
    CHECK(next && complete);
    trace << " hints " << int(flags) << (mono ? " mono" : "");
    if (fails(counts.hints, script.hints)) return false;
    mask = 1 + flags + 256 * mono;
    return true;
  }
  static bool raster(void* raw, const XpGlyphTarget& t, uint8_t pass) {
    const auto& page = *static_cast<ViewerPage*>(raw);
    CHECK(page.complete && page.rows);
    CHECK(t.strip == 1 && t.bufferLen == uint32_t(t.rows * t.stride) && t.stride == residentpanel::stride());
    CHECK(t.width == residentpanel::width() && t.height == residentpanel::height() && !t.plane);
    if (fails(counts.raster, script.raster)) return false;
    uint32_t seed = hash(page.content, page.mask);
    for (uint32_t v : {uint32_t(t.orientation), uint32_t(t.absolute), uint32_t(pass), uint32_t(t.clip.left),
                       uint32_t(t.clip.top), uint32_t(t.clip.right), uint32_t(t.clip.bottom)})
      seed = hash(seed, v);
    // Each byte depends on its place on the panel, not on its place in the band.
    auto* out = t.buffer;
    const uint32_t start = t.originY * t.stride, length = t.bufferLen;
    for (uint32_t i = 0; i < length; ++i) out[i] = seed ^ (start + i) ^ (start + i) >> 8;
    return true;
  }
  static bool logical(void* raw, const XpGlyphTarget& target) { return raster(raw, target, 0); }
};

#ifdef VIEWER_PASSES
#include "Frame.h"
#else
// The composed frame belongs to row 24. This double keeps its calls and its ownership.
class ListBandPresentation {
 public:
  struct Popup {
    enum class Kind : uint8_t { Empty, Message };
    const char* message = nullptr;
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  struct Receipt {
    mutable Popup popups[2]{};
  };
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  using Release = void (*)(void*);
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  explicit ListBandPresentation(GfxRenderer&, const XpUiScene&) {}
  ~ListBandPresentation() {
    if (release) release(owner);
    trace << " drop-frame";
  }
  bool prepareRaster(Raster next, void* data, Release drop) {
    trace << " frame-image";
    paint = next;
    owner = data;
    release = drop;
    return !fails(counts.frame, script.frame);
  }
  bool prepareWhite() {
    trace << " frame-white";
    return !fails(counts.frame, script.frame);
  }
  bool prepare(const XpUiPaint&, Freeze, bool) {
    trace << " frame-scene";
    return !fails(counts.frame, script.frame);
  }
  bool stamp(void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect), void*, const XpUiCommand&, XpUiRect) {
    return true;
  }
  void replay(const Receipt& next, bool) { receipt = &next; }
  bool install() {
    trace << " frame-install";
    return true;
  }
  bool paintRows(uint8_t* out, int first, int count) {
    if (!paint) {
      memset(out, 255, count * residentpanel::stride());
      return true;
    }
    XpPageTarget page{};
    renderer.pageTarget(page, false);
    auto& t = page.glyphs;
    t.buffer = out;
    t.strip = 1;
    t.originY = first;
    t.rows = count;
    t.bufferLen = count * t.stride;
    return paint(owner, t);
  }
  static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use, void* context,
                      DetachedRows* detached) {
    if (detached) {
      static constexpr DetachedRows::Operations ops{[](void*, int, int) -> const uint8_t* { return nullptr; },
                                                    [](void* p) { delete static_cast<ListBandPresentation*>(p); }};
      detached->adopt(frame.release(), ops);
      return true;
    }
    PresentationRows rows{
        frame.get(),
        [](void* p, uint8_t* out, int first, int count) {
          return static_cast<ListBandPresentation*>(p)->paintRows(out, first, count);
        },
        [](void* p, const PopupRequest& request) { return static_cast<ListBandPresentation*>(p)->submit(request); }};
    use(context, rows);
    return true;
  }

 private:
  bool submit(const PopupRequest& request) {
    trace << " frame-popup " << (request.message ? request.message : "progress") << ' ' << request.progress;
    if (fails(counts.popup, script.popup, script.popups)) return false;
    const unsigned at = receipt->popups[0].kind == Popup::Kind::Empty ? 0 : 1;
    if (request.message) receipt->popups[at] = {request.message, INT16_MIN, Popup::Kind::Message};
    return true;
  }
  Raster paint = nullptr;
  void* owner = nullptr;
  Release release = nullptr;
  const Receipt* receipt = nullptr;
};
#endif

struct ReaderActionLabels {
  static constexpr uint8_t noProgress = UINT8_MAX;
  const char* messages[2]{};
  uint8_t progress[2]{noProgress, noProgress};
};
// A double of the Rust labels (app/epub/render/actions.rs). It nests the page like them and adds no pixels.
struct ReaderActionPresentation {
  using Remember = bool (*)(void*, const ReaderActionLabels&);
  static bool replay(GfxRenderer&, PresentationSource root, PresentationSource::Replay page, ReaderActionLabels labels,
                     Remember, PresentationSource::Use, void*, DetachedRows*, bool repeat);
};

#include "components/ResidentImageFrame.h"
