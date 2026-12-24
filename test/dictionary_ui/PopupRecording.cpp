// Observe the native renderer calls before clipping and rasterization. Each capture owns its trace.
#include <PresentationSource.h>
#include <xp_font_registry.h>
#include <xp_ui.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <bit>
#include <cassert>
#include <climits>
#include <iostream>
#include <memory>
#include <sstream>

#include "Deliver.h"
#include "components/themes/lyra/Lyra3CoversTheme.h"
#include "components/themes/roundedraff/RoundedRaffTheme.h"

#define LOG_ERR(...) ((void)0)
constexpr int UI_12_FONT_ID = 12;
#define LOG_INF(...) ((void)0)
static unsigned refreshes, publications;
static bool installOk = true;
static int transferredRows = residentpanel::height();
static int* widthOnReload;
static int* footerWidth;
static std::string painted;

enum class WhiteFault { None, Strip, Inversion, Generation, Transfer, Metrics, Pin, End };
static WhiteFault whiteFault;
static std::string events;
static int denied, allocations;
static bool allocate(char kind, size_t bytes) {
  events += kind + std::to_string(bytes);
  return ++allocations != denied;
}

struct XpUiPlan {
  std::ostringstream calls;
  bool ready = true;
};
static std::atomic<uint32_t> fontTableGeneration{1};
static XpScreenPixels admission = XP_FONT_SCREEN_BOUND;
static bool invalidate, reject, loadedNull;
static unsigned scans, pins, ends, loads;
static std::string firstPass;
XpUiPlan* xp_ui_plan_create(uint16_t, uint16_t, size_t budget) {
  assert(budget <= 24576);
  return allocate('P', budget) && budget >= sizeof(XpUiPlan) ? new XpUiPlan : nullptr;
}
size_t xp_ui_plan_bytes(const XpUiPlan*) { return sizeof(XpUiPlan); }
bool xp_ui_plan_ready(const XpUiPlan* p) { return p && p->ready; }
bool xp_font_files_begin(const XpLoadedFonts*) { return whiteFault != WhiteFault::Metrics; }
void xp_font_files_cancel(const XpLoadedFonts*) {}
bool xp_font_screen_scan_pixels(const XpLoadedFonts*) {
  ++scans;
  return true;
}
bool xp_font_screen_pin_resident(const XpLoadedFonts*) {
  ++pins;
  return whiteFault != WhiteFault::Pin;
}
bool xp_font_screen_end(const XpLoadedFonts*) {
  ++ends;
  return whiteFault != WhiteFault::End;
}
XpScreenPixels xp_font_screen_load_pixels(const XpLoadedFonts*, uint8_t mode, XpUiPlan* plan) {
  ++loads;
  assert(mode == (widthOnReload ? XP_PIXELS_ONLY : XP_PIXELS_KERNING));
  loadedNull = !plan;
  if (!plan) return XP_FONT_SCREEN_FAILED;
  firstPass = plan->calls.str();
  if (admission == XP_FONT_SCREEN_RELOADED) {
    ++fontTableGeneration;
    if (widthOnReload) *widthOnReload = 177;
    if (footerWidth) *footerWidth = 177;
  }
  return admission;
}

enum class Color { Black, White };
namespace EpdFontFamily {
enum Style { REGULAR, BOLD };
}
struct GfxRenderer {
  enum class Orientation { Portrait, Landscape };
  Orientation orientation = Orientation::Portrait;
  Orientation getOrientation() const { return orientation; }
  void setOrientation(Orientation value) { orientation = value; }
  const PresentationSource* displayed = nullptr;
  const PresentationSource* displayedSource() const { return displayed; }
  const PresentationSource* presentationSource() const { return displayed; }
  void publishPresentation(const PresentationSource* next) {
    displayed = next;
    events += 'U';
    ++publications;
  }
  void publishPresentation(void*, PresentationSource::Replay) {
    events += 'U';
    ++publications;
  }
  void displayBuffer() const {
    events += 'F';
    ++refreshes;
  }
  struct Cache {
    void releaseSdFontCaches() {}
  };
  Cache* getFontCacheManager() { return nullptr; }
  bool drawUiScene(const XpUiScene&) {
    plan->calls << " toolbar";
    return true;
  }
  bool sd = false;
  int w = 528, h = 792, measured = 113, line = 23;
  XpUiPlan* plan = nullptr;
  struct RecordScope {
    GfxRenderer& renderer;
    RecordScope(GfxRenderer& r, XpUiPlan& p, const XpUiRecorder* = nullptr) : renderer(r) {
      assert(!r.plan);
      r.plan = &p;
    }
    ~RecordScope() { renderer.plan = nullptr; }
  };
  const GfxRenderer& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const {
    static XpLoadedFonts fonts{};
    return &fonts;
  }
  bool isSdCardFont(int) const { return sd; }
  int getScreenWidth() const { return w; }
  int getScreenHeight() const { return h; }
  int getTextWidth(int, const char* text, EpdFontFamily::Style) const {
    events += "W" + std::to_string(measured);
    return !strcmp(text, "second") ? measured / 2 : measured;
  }
  int getLineHeight(int) const {
    events += 'H';
    return line;
  }
  std::array<int, 4> getClipRect() const { return {}; }
  void setClipRect(int, int, int, int) {}
  void fillRect(int x, int y, int width, int height, bool black) const {
    fillRoundedRect(x, y, width, height, 0, black ? Color::Black : Color::White);
  }
  void fillRoundedRect(int x, int y, int width, int height, int radius, Color ink) const {
    plan->calls << " F " << x << ' ' << y << ' ' << width << ' ' << height << ' ' << radius << ' ' << int(ink);
  }
  void drawRect(int x, int y, int width, int height, int stroke, bool black) const {
    plan->calls << " S " << x << ' ' << y << ' ' << width << ' ' << height << ' ' << stroke << ' ' << !black;
  }
  void drawText(int font, int x, int y, const char* label, bool black, EpdFontFamily::Style style) const {
    assert(font == UI_12_FONT_ID);
    plan->calls << " T " << x << ' ' << y << ' ' << label << ' ' << style << ' ' << black;
    if (invalidate) ++fontTableGeneration;
    if (reject) plan->ready = false;
  }
};
struct UITheme {
  ThemeMetrics metrics = BaseMetrics::values;
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  const ThemeMetrics& getMetrics() const { return metrics; }
  void drawButtonHints(GfxRenderer& renderer, const char* a, const char* b, const char* c, const char* d) const {
    assert(!strcmp(a, "down") && !strcmp(b, "back") && !strcmp(c, "select") && !strcmp(d, "up"));
    renderer.plan->calls << " hints";
  }
};
#define GUI UITheme::getInstance()
constexpr int STR_ERROR_GENERAL_FAILURE = 1;
const char* tr(int id) {
  assert(id == STR_ERROR_GENERAL_FAILURE);
  return "failure";
}
struct OptionPopup {
  void publishGeometry() const { assert(false); }
  void paintFrozen(GfxRenderer&, int) const { assert(false); }
  void paintFrozenDialog(GfxRenderer& renderer, int selection) const {
    renderer.plan->calls << " dialog " << selection;
  }
};
struct SavedOptionDialog;
template <class T, class... Args>
auto makeUniqueNoThrow(Args&&... args) {
  if constexpr (std::is_array_v<T>) {
    if (!allocate('A', sizeof(std::remove_extent_t<T>) * (args * ...))) return std::unique_ptr<T>{};
  } else if (!allocate('O', sizeof(T))) {
    return std::unique_ptr<T>{};
  }
  return std::make_unique<T>(std::forward<Args>(args)...);
}

struct ListBandPresentation {
#include "popup.inc"
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  using Release = void (*)(void*);
  using OwnedPlan = std::unique_ptr<XpUiPlan>;
  enum class PopupUnderlay { Standard, Bookmarks, Settings };
  PopupUnderlay popupUnderlay = PopupUnderlay::Standard;
  GfxRenderer local;
  GfxRenderer& renderer;
  ListBandPresentation() : renderer(local) {}
  ListBandPresentation(GfxRenderer& r, XpUiScene) : renderer(r) {}
  std::unique_ptr<uint8_t[]> scratch;
  bool complete = true;
  int completedRows = 0;
  ~ListBandPresentation();
  bool installed = false, wireInverted = false;
  static constexpr int bandRows = residentpanel::bandRows;
#ifdef WHITE_FEED_TEST
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);
#else
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t) { assert(false); }
#endif
  unsigned calls = 0;
  struct Source {
    size_t size;
    void* owner;
    uint8_t* scratch;
    uint32_t bytes;
    int rows, width;
    decltype(&feed) read;
  };
  struct {
    Source source;
    struct {
      int previous;
    } window;
  } homeSource{};
  enum class WindowScreen { Popup };
  bool listWindow(WindowScreen) { assert(false); }
  bool install(bool = false);
  bool prepareWhite();
  static bool showWhitePopup(GfxRenderer&, const PopupRequest&);
  bool submitPopup(const PopupRequest&);
  bool prepareRaster(bool (*)(void*, const XpGlyphTarget&), void*, Release, uint8_t* = nullptr) {
    scratch = makeUniqueNoThrow<uint8_t[]>(residentpanel::bandBytes());
    return scratch != nullptr;
  }
  uint8_t* redrawRasterStrip() const { return scratch.get(); }
  const uint8_t* preparedBand(int first, int count) {
    return paintRows(scratch.get(), first, count) ? scratch.get() : nullptr;
  }
  bool prepareMessages(const Popup*, unsigned);
  void accountUnderlay(size_t bytes) { underlayPlanBytes = bytes; }
  uint32_t fontGeneration = fontTableGeneration.load();
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0, planCapacity = 0, checkedPopups = UINT_MAX;
  size_t underlayPlanBytes = 0;
  struct Receipt {
    mutable Popup popups[2]{};
    bool listWindows = false, operationDigest = false;
    PresentationSource source{};
    uint32_t pixelDigest = 0;
    mutable uint32_t popupOrOutsideDigest = 0;
  } receipt;
  const Receipt* original = &receipt;
  Receipt* recording = nullptr;
  bool operationSignature(uint32_t&) { return false; }
  void record(Receipt& value) { recording = &value; }
#include "replay_receipt.inc"
  bool publishPopup = false, popupsDeferred = true;
  bool checkPixels(uint32_t) { assert(false); }
  void includeHeaderMetrics() {}
  size_t planBytes() const;
  bool reservePopupPlans(unsigned);
  bool capturePopup(const Popup&, unsigned);
  bool restorePopups();

  // recordList drives the KOReader error footer through its actual scan and retry loop.
  XpUiCommand command{};
  XpUiScene scene{&command};
  XpUiPaint resources{};
  XpUiPreviewDraw preview{};
  XpGlyphTarget target{};
  XpUiCommand* homeTitle = nullptr;
  struct Cuts {
    unsigned generation;
    void invalidate() { assert(false); }
  } *chapterCuts = nullptr, *rowCuts = nullptr;
  bool stamp(Paint, void*, const XpUiCommand&, XpUiRect, Release = nullptr);
  bool recordList(Freeze, void*);
  bool text(const XpUiCommand&, XpUiRect, const char*) { assert(false); }
  uint8_t* strip() { return scratch.get(); }
  bool paintRows(uint8_t*, int, int) {
    events += 'B';
    painted.clear();
    for (unsigned i = 0; i < popupCount; ++i) painted += popupPlans[i]->calls.str();
    return whiteFault != WhiteFault::Strip;
  }
};
#include "methods.inc"
// Each frame has its own renderer. The request has the address of a field of its frame.
static GfxRenderer& popupRenderer(const RustRecording& request) {
  auto* at = reinterpret_cast<uint8_t*>(request.generation) - offsetof(ListBandPresentation, fontGeneration);
  return reinterpret_cast<ListBandPresentation*>(at)->renderer;
}
static void popupHeaderMetrics() {}
bool ListBandPresentation::prepareMessages(const Popup* messages, unsigned length) {
  if (!reservePopupPlans(1)) return false;
  const RustRecording request{messages, 24 * 1024 - planBytes(), &fontGeneration, popupUnderlay, listPlan != nullptr};
  popupPlans[0].reset(
      recordPopups(renderer, messages, length, request.budget, fontGeneration, popupUnderlay, request.list));
  popupCount = popupPlans[0] != nullptr;
  return popupCount;
}

using Frame = ListBandPresentation;
using Popup = Frame::Popup;
struct SleepListLeaf {
  enum class Kind { Footer, Custom } kind = Kind::Footer;
  const char* labels[4]{};
  bool (*custom)(GfxRenderer&, Frame&, const XpUiCommand&, XpUiRect, const SleepListLeaf&) = nullptr;
};
static bool footer(void*, Frame& frame, const XpUiCommand& c, XpUiRect clip) {
  struct {
    struct Labels {
      const char *btn1, *btn2, *btn3, *btn4;
    };
    Labels mapLabels(const char* back, const char* select, const char* up, const char* down) {
      return {down, back, select, up};
    }
  } mappedInputManager;
  struct KOReaderBands {
    bool saveError;
  } bands{true};
  struct View {
    void* bands;
  } snapshot{&bands};
  auto* view = &snapshot;
  SleepListLeaf leaf{.labels = {"back", "select", "up", "down"}};
  enum { XP_KO_HINTS };
  switch (XP_KO_HINTS) {
#include "ko.inc"
  }
  assert(leaf.kind == SleepListLeaf::Kind::Custom && leaf.custom);
  return leaf.custom(frame.renderer, frame, c, clip, leaf);
}
bool xp_ui_plan_scene(XpUiPlan* plan, const XpUiScene* scene, uint8_t, XpGlyphClip, const XpUiRecorder* recorder,
                      bool*) {
  return recorder->resource(recorder->context, plan, scene->commands, {}, nullptr, 0);
}
static Popup message(const char* label, int16_t value = INT16_MIN) {
  Popup p{};
  p.kind = Popup::Kind::Message;
  p.message = label;
  p.value = value;
  return p;
}

static void admissionChecks() {
  Frame f;
  f.receipt.popups[0] = message("first");

  f.underlayPlanBytes = 24576;
  assert(!f.restorePopups() && !f.popupPlans && !f.popupCount);
  f.underlayPlanBytes = 0;
  reject = true;
  assert(!f.restorePopups() && !f.popupPlans[0] && !f.popupCount);
  reject = false;
  loadedNull = false;
  invalidate = true;
  assert(!f.restorePopups() && !f.popupPlans[0] && !f.popupCount && pins == ends);
  invalidate = false;
  f.renderer.sd = true;
  assert(!f.restorePopups() && loadedNull && !f.popupCount);
  f.fontGeneration = fontTableGeneration.load();
  admission = XP_FONT_SCREEN_RELOADED;
  assert(!f.restorePopups() && !loadedNull && !f.popupCount && !f.popupPlans[0]);
  f.fontGeneration = fontTableGeneration.load();
  admission = XP_FONT_SCREEN_BOUND;
  assert(f.restorePopups() && f.popupCount == 1);
  f.checkedPopups = 1;
  f.receipt.popups[1] = message("second", 50);
  auto* first = f.popupPlans[0].get();
  auto before = first->calls.str();
  assert(before.find(" first ") != std::string::npos);
  admission = XP_FONT_SCREEN_FAILED;
  assert(!f.restorePopups() && f.popupCount == 1 && !f.popupPlans[1]);
  admission = XP_FONT_SCREEN_DEGRADED;
  assert(f.restorePopups() && f.popupCount == 2 && f.checkedPopups == 1);
  assert(f.popupPlans[0].get() == first && first->calls.str() == before);
  assert(f.popupPlans[1]->calls.str().find(" second ") != std::string::npos && f.planBytes() <= 24576);

  Frame ko;
  ko.command.font = 4;
  scans = loads = pins = ends = 0;
  admission = XP_FONT_SCREEN_RELOADED;
  assert(ko.recordList(footer, nullptr));
  assert(scans == 1 && loads == 1 && pins == 1 && ends == 1);
  assert(ko.fontGeneration == fontTableGeneration && ko.listPlan->calls.str() == firstPass);
  footerWidth = &ko.renderer.measured;
  assert(ko.recordList(footer, nullptr));
  footerWidth = nullptr;
  assert(firstPass.starts_with(" hints F ") && firstPass.find(" failure ") != std::string::npos);
  assert(ko.listPlan->calls.str() != firstPass);
  const auto retried = ko.listPlan->calls.str();
  admission = XP_FONT_SCREEN_BOUND;
  assert(ko.recordList(footer, nullptr) && ko.listPlan->calls.str() == retried);
  loadedNull = false;
  invalidate = true;
  assert(!ko.recordList(footer, nullptr) && loadedNull);
  invalidate = false;
  reject = true;
  assert(!ko.recordList(footer, nullptr));
  reject = false;
}

static void trace(Frame& frame, int16_t value) {
  auto& r = frame.renderer;
  const auto& m = GUI.metrics;
  std::cout << r.w << ' ' << r.h << ' ' << r.measured << ' ' << r.line << ' '
            << std::bit_cast<uint32_t>(m.popupTopOffsetRatio) << ' ' << m.popupMarginX << ' ' << m.popupMarginY << ' '
            << m.popupFrameThickness << ' ' << m.popupCornerRadius << ' ' << m.popupTextBaselineOffsetY << ' '
            << m.popupTextBold << ' ' << m.popupTextInverted << ' ' << m.popupProgressBarHeight << ' '
            << m.popupProgressClampPercent << ' ' << m.popupProgressDrawOutline << ' ' << m.popupProgressOutlineInverted
            << ' ' << m.popupProgressFillInverted << ' ' << value;
  const auto label = message("loading", value);
  assert(frame.capturePopup(label, 0));
  std::cout << " message" << frame.popupPlans[0]->calls.str();
  if (value != INT16_MIN) {
    const auto bounds = BaseTheme::popupBounds(r, label.message);
    Popup bar{};
    bar.kind = Popup::Kind::Progress;
    bar.progressBounds = &bounds;
    bar.value = value;
    assert(frame.capturePopup(bar, 0));
    std::cout << " progress" << frame.popupPlans[0]->calls.str();
  } else {
    frame.command.font = 4;
    assert(frame.recordList(footer, nullptr));
    std::cout << " ko" << frame.listPlan->calls.str();
  }
  std::cout << '\n';
}
#include "PopupReplay.h"

int main() {
  admissionChecks();
  for (const auto& metrics :
       {BaseMetrics::values, LyraMetrics::values, Lyra3CoversMetrics::values, RoundedRaffMetrics::values}) {
    GUI.metrics = metrics;
    replayChecks();
    for (auto [w, h] : {std::pair{528, 792}, {792, 528}, {480, 800}, {800, 480}}) {
      for (int width : {0, 1, 113, 1201}) {
        Frame frame;
        frame.renderer.w = w;
        frame.renderer.h = h;
        frame.renderer.measured = width;
        for (int value : {int(INT16_MIN), -1, 0, 1, 99, 100, 101}) trace(frame, value);
      }
    }
  }
}
