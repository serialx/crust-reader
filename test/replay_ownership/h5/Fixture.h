#pragma once

#include <PresentationSource.h>
#include <xp_page_paint.h>

#include <array>
#include <atomic>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <optional>
#include <sstream>

#define CHECK(expr)                                      \
  do {                                                   \
    if (!(expr)) {                                       \
      std::fprintf(stderr, "%d: %s\n", __LINE__, #expr); \
      std::abort();                                      \
    }                                                    \
  } while (false)

struct Target {
  int32_t width = residentpanel::width(), height = residentpanel::height(), stride = residentpanel::stride();
  uint8_t plane = 0, strip = 0, scanning = 0;
  bool band = true, inverted = false, allowInversion = false, raster = false;
};
enum class Fault { None, Scratch, Scan, Stale, Leaf, ScanGeneration, RetryPlan, Pin, End, RetryGeneration, First };
struct Case {
  XpScreenPixels admission = XP_FONT_SCREEN_BOUND;
  Fault fault = Fault::None;
  Target target;
  size_t underlay = 0;
  bool outerMetrics = false;
  bool empty = false, missingClear = false, missingCommands = false;
  bool noCaches = false, slots = false;
  uint32_t lookup = 7;
};
static Case input;
static std::atomic<uint32_t> fontTableGeneration;
static std::ostringstream trace;
static int width;
static bool pinned, active;
static const std::array<int, 4> original{2, 3, 470, 700};
static struct {
  bool usesBandPath() const { return input.target.band; }
  bool isInverted() const { return input.target.inverted; }
} display;

struct GfxRenderer {
  static constexpr int BW = 0;
  std::array<int, 4> clip = original;
  const auto& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const {
    static XpLoadedFonts fonts{};
    return &fonts;
  }
  auto getClipRect() const { return clip; }
  void setClipRect(int x, int y, int w, int h) { clip = {x, y, w, h}; }
  void pageTarget(XpPageTarget& page) const {
    auto& g = page.glyphs;
    const auto& t = input.target;
    g.width = t.width;
    g.height = t.height;
    g.stride = t.stride;
    g.strip = t.strip;
    g.plane = t.plane;
    g.scanning = t.scanning;
    g.orientation = 1;
    g.clip = {2, 3, 472, 703};
  }
  struct RecordScope {
    RecordScope(GfxRenderer&, XpUiPlan&) {
      CHECK(!active);
      active = true;
    }
    ~RecordScope() { active = false; }
  };
};

template <class T>
auto makeUniqueNoThrow(size_t bytes) {
  trace << " strip " << bytes;
  return input.fault == Fault::Scratch ? std::unique_ptr<T>{} : std::make_unique<T>(bytes);
}
struct DropPlan {
  void operator()(XpUiPlan* plan) const {
    trace << " drop";
    xp_ui_plan_drop(plan);
  }
};
struct Cuts {
  uint32_t generation = 17;
  bool valid = true;
  void invalidate() { valid = false; }
};
struct ListBandPresentation {
  using OwnedPlan = std::unique_ptr<XpUiPlan, DropPlan>;
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Release = void (*)(void*);
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  GfxRenderer renderer;
  XpGlyphTarget target{};
  XpUiScene scene{};
  XpUiPaint resources{};
  XpUiPreviewDraw preview{};
  std::unique_ptr<uint8_t[]> scratch;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned planCapacity = 0, checkedPopups = 0;
  uint16_t underlayPlanBytes = 0;
  void accountUnderlay(size_t);
  bool complete = false, wireInverted = false, raster = false;
  std::optional<int> sampledHeader = 1;
  uint32_t fontGeneration = 0;
  Cuts rows, chapters;
  Cuts *rowCuts = &rows, *chapterCuts = &chapters;
  XpUiCommand title{.resource = 91}, *homeTitle = &title;
  uint8_t* strip() const { return scratch.get(); }
  size_t planBytes() const;
  bool collect(const XpUiPaint&, bool);
  const XpUiCommand* collectedResource(uint32_t) const;
  bool stamp(Paint, void*, const XpUiCommand&, XpUiRect, Release);
  bool recordList(Freeze, void*);
  bool freezeResources(Freeze, void*);
  bool text(const XpUiCommand&, XpUiRect clip, const char* value) {
    trace << " text " << value << " " << clip.w;
    return xp_ui_plan_ready(listPlan.get());
  }
  bool paintRows(uint8_t* dest, int first, int count) {
    CHECK(dest && dest == strip() && !active);
    trace << " first " << first << " " << count << " gen " << fontGeneration << " bytes " << planBytes()
          << " signature " << xp_ui_plan_signature(listPlan.get(), 0);
    return input.fault != Fault::First;
  }
};

// Script the font service around the real plan arena and scene walk.
extern "C" bool h5_begin() {
  trace << " metrics";
  return !input.outerMetrics;
}
extern "C" void h5_cancel() { trace << " cancel"; }
extern "C" bool h5_scan() {
  trace << " scan";
  return input.fault != Fault::Scan;
}
extern "C" bool h5_pin() {
  trace << " pin";
  pinned = true;
  return input.fault != Fault::Pin;
}
extern "C" uint32_t h5_generation() { return fontTableGeneration.load(); }
extern "C" bool h5_end() {
  CHECK(!active);
  trace << " end";
  if (input.fault == Fault::RetryGeneration) ++fontTableGeneration;
  return input.fault != Fault::End;
}
static XpScreenPixels load(uint8_t mode, XpUiPlan* plan) {
  CHECK(!active && mode == XP_PIXELS_KERNING);
  trace << (plan ? " bind" : " null");
  if (!plan) return XP_FONT_SCREEN_FAILED;
  if (input.admission == XP_FONT_SCREEN_RELOADED) width = 177;
  if (input.admission != XP_FONT_SCREEN_RESIDENT) ++fontTableGeneration;
  return input.admission;
}
static XpUiPlan* create(uint16_t w, uint16_t h, size_t bytes) {
  trace << " create " << bytes;
  if (input.fault == Fault::RetryPlan && width == 177) return nullptr;
  return xp_ui_plan_create(w, h, bytes);
}
static bool record(XpUiPlan* plan, const XpUiScene* scene, uint8_t orientation, XpGlyphClip clip,
                   const XpUiRecorder* recorder, bool* truncated) {
  CHECK(active && !recorder->preview->title);
  trace << (truncated ? " prefix" : " atomic");
  const bool ok = xp_ui_plan_scene(plan, scene, orientation, clip, recorder, truncated);
  recorder->preview->title = "pass";
  if (truncated && *truncated) trace << " truncated";
  return ok;
}

#define LOG_ERR(...) ((void)0)
#define xp_font_files_begin(fonts) h5_begin()
#define xp_font_files_cancel(fonts) h5_cancel()
#define xp_font_screen_scan_pixels(fonts) h5_scan()
#define xp_font_screen_pin_resident(fonts) h5_pin()
#define xp_font_screen_end(fonts) h5_end()
#define xp_font_screen_load_pixels(fonts, mode, plan) load(mode, plan)
#define xp_ui_plan_create create
#define xp_ui_plan_scene record
#include "native.inc"
#undef xp_ui_plan_scene
#undef xp_ui_plan_create
