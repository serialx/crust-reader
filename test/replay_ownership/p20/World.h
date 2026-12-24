#pragma once

// One scripted world under the shipping XTC page. It serves the headers those files include.
// Every physical call is traced, so two runs with equal traces did the same work in the same order.
#include <BoardConfig.h>
#include <Memory.h>
#include <PresentationSource.h>
#include <esp_memory_utils.h>
#include <xp_display.h>
#include <xp_page_paint.h>
#include <xp_simple_screen.h>
#include <xp_ui.h>
#include <xp_ui_boot.h>

#include <algorithm>
#include <atomic>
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
#define LOG_INF(tag, format, ...) logged(__VA_ARGS__)
#define LOG_ERR(tag, text) (trace << " error " << text)
#define LOG_DBG(tag, text) (trace << ' ' << tag ": " text " 0")

inline std::ostringstream trace;
template <class... Args>
void logged(const Args&... args) {
  trace << " log";
  ((trace << ' ' << args), ...);
}
inline uint32_t hash(uint32_t seed, uint32_t value) {
  value = (seed ^ value) * 2654435761u;
  return value ^ value >> 15;
}

// Which physical step fails. A count is the call number, from 1.
struct Script {
  uint32_t deny = 0;     // first refused allocation
  uint32_t denials = 1;  // refused allocations from there
  uint32_t decode = 0;   // page read
  uint32_t decodes = 1;
  uint32_t code = 1;      // its result: 1 I/O, 2 shortage
  uint32_t raster = 0;    // page rows
  uint32_t mask = 0;      // status bar
  uint32_t install = 0;   // display source
  uint32_t popup = 0;     // recorded message
  uint32_t list = 0;      // recorded error line
  uint32_t snapshot = 0;  // render target
  uint32_t targets = 0;   // bits a target must not have
  uint32_t reads = 0;     // a wrong band request of the panel
  uint32_t orientation = 0;
  uint32_t rewrite = 0;   // other page bytes on the card
  uint32_t identity = 0;  // another file with equal bytes
  int32_t width = 200;    // of the error line
  bool lost = false;      // the file is gone
  bool planes = false;    // the controller asks for planes
  bool idle = false;      // the controller reads nothing for the base update
  bool status = false;    // status bar on
  bool untitled = false;
  bool inverted = false;
};
inline Script script;
struct Counts {
  uint32_t deny, decode, raster, mask, install, popup, list, snapshot;
};
inline Counts counts;
inline uint32_t clockSamples;
inline bool fails(uint32_t& count, uint32_t at, uint32_t length = 1) {
  ++count;
  return at && count >= at && count < at + length;
}
inline void play(const Script& next) {
  script = next;
  counts = {};
}

struct Display {
  XpDisplaySource* source = nullptr;
  bool isInverted() const { return script.inverted; }
  bool usesBandPath() const { return true; }
  bool supportsProgressWindow() const { return false; }
  bool setResidentTextSource(XpDisplaySource* next, bool replace = false) {
    CHECK(!replace);
    if (next) {
      const auto* planes = reinterpret_cast<const XpDisplayPlaneSource*>(next);
      const bool gray = next->struct_size == sizeof(XpDisplayPlaneSource);
      CHECK(gray ? planes->paint_plane != nullptr : next->struct_size >= sizeof(XpDisplaySource));
      CHECK(next->rows == residentpanel::bandRows && next->capacity == uint32_t(residentpanel::bandBytes()));
      CHECK(next->width == residentpanel::width() && next->scratch && next->ctx && next->paint);
      trace << (gray ? " install-planes" : " install");
      if (fails(counts.install, script.install)) {
        trace << " denied";
        return false;
      }
    } else {
      trace << " detach";
    }
    source = next;
    return true;
  }
  void abandonResidentText() { trace << " abandon"; }
};
inline Display display;

// Values a band must replace, and values it must keep.
inline XpGlyphTarget pageGlyphs() {
  static uint8_t frame;
  XpGlyphTarget t{&frame,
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
  switch (script.targets) {
    case 1:
      --t.width;
      break;
    case 2:
      --t.height;
      break;
    case 3:
      --t.stride;
      break;
    case 4:
      t.strip = 1;
      break;
    case 5:
      t.scanning = 1;
      break;
    case 6:
      t.plane = 1;
      break;
    case 7:
      --t.bufferLen;
      break;
  }
  return t;
}

struct Rect {
  int x, y, width, height;
};
constexpr int UI_12_FONT_ID = 1212, SMALL_FONT_ID = 8;
struct EpdFontFamily {
  using Style = int;
};
// The publication rules come from GfxRenderer.h.
class GfxRenderer {
  mutable const PresentationSource* lastSource = nullptr;
  mutable OwnedPresentation* navigationOrigin_ = nullptr;
  mutable PresentationSource directSource{};

 public:
  enum { BW };
  using Orientation = uint32_t;
#include "publication.inc"
  bool direct(const PresentationSource* source) const { return source == &directSource; }
  void pageTarget(XpPageTarget& out, bool = true) const {
    out = {};
    out.glyphs = pageGlyphs();
  }
  const GfxRenderer& getFontMap() const { return *this; }
  const void* raw() const { return nullptr; }
  Orientation getOrientation() const { return script.orientation; }
  void setOrientation(Orientation value) const { script.orientation = value; }
  int getScreenWidth() const { return residentpanel::height(); }
  int getScreenHeight() const { return residentpanel::width(); }
  int getLineHeight(int font) const { return font == UI_12_FONT_ID ? 33 : 1; }
  int getTextWidth(int font, const char* text, int style) const {
    return script.width + 256 * !*text + font % 2 + style;
  }
  void drawUiText(const XpUiCommand&, XpUiRect, const char*) const { CHECK(false); }
  bool drawUiScene(const XpUiScene&, const XpUiPaint*) const { return false; }
  void displayBuffer() const { CHECK(false); }
};
extern GfxRenderer renderer;

// A recorded plan: a digest that marks its pixels. Row 20 does not change the recorder.
struct XpUiPlan {
  uint32_t seed;
  bool clear;
};
struct OptionPopup;
struct SavedOptionDialog;
struct StatusPreviewSample {};
struct HeaderSample {};
struct RowCuts {};
struct BaseTheme {
  static Rect popupBounds(const GfxRenderer&, const char* text) { return {10, 20, int(strlen(text)) * 8, 40}; }
};
extern std::atomic<uint32_t> fontTableGeneration;
// A double of the text recorder.
inline bool drawText(const XpUiCommand& c, const std::string& value, int w, int h, uint32_t& seed) {
  trace << " text " << value << ' ' << c.font << ' ' << c.rect.x << ',' << c.rect.y << ',' << c.rect.w << ','
        << c.rect.h << " style " << int(c.style) << " align " << int(c.align) << " clip " << w << 'x' << h;
  seed = hash(seed, c.rect.x);
  return !fails(counts.list, script.list);
}

struct ListFields {
  using Paint = void (*)(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect);
  using Raster = bool (*)(void*, const XpGlyphTarget&);
  using Release = void (*)(void*);
  struct Popup {
    enum class Kind : uint8_t { Empty, Message };
    const char* message = nullptr;
    int16_t value = INT16_MIN;
    Kind kind = Kind::Empty;
  };
  struct Receipt {
    uint32_t pixelDigest;
    HeaderSample status;
    bool operationDigest;
  };
  struct DropPlan {
    void operator()(XpUiPlan* plan) const { delete plan; }
  };
  using OwnedPlan = std::unique_ptr<XpUiPlan, DropPlan>;
  ListFields(GfxRenderer& renderer, const XpUiScene& scene, bool invert)
      : renderer(renderer), scene(scene), invert(invert) {}
  GfxRenderer& renderer;
  XpUiScene scene;
  XpGlyphTarget target{};
  XpDisplayHomeSource homeSource{};
  XpUiPaint resources{};
  std::unique_ptr<uint8_t[]> scratch;
  uint8_t* borrowedStrip = nullptr;
  uint16_t completedRows = 0;
  bool popupsDeferred = false;
  unsigned calls = 0;
  std::unique_ptr<HeaderSample> sampledHeader;
  uint32_t fontGeneration = 0;
  bool complete = false, installed = false;
  const bool invert;
  bool wireInverted = false;
  const DetachedRows* detachedUnderlay = nullptr;
  Raster raster = nullptr;
  void* rasterOwner = nullptr;
  Release releaseRaster = nullptr;
  Receipt* recording = nullptr;
  const Receipt* original = nullptr;
  uint16_t underlayPlanBytes = 0;
  struct {
    bool capture = false;
  } preview;
  OwnedPlan listPlan;
  std::unique_ptr<OwnedPlan[]> popupPlans;
  unsigned popupCount = 0, checkedPopups = 0;
};
// The shipping methods of ListBandPresentation.cpp over the fields they use. The padding gives
// the frame one size on every host: rows.rs requests the same block.
class ListBandPresentation : public ListFields {
  uint8_t padding[512 - sizeof(ListFields)];

 public:
  using Freeze = bool (*)(void*, ListBandPresentation&, const XpUiCommand&, XpUiRect);
  struct Frozen;
  ListBandPresentation(GfxRenderer& renderer, const XpUiScene& scene, bool invert = false)
      : ListFields(renderer, scene, invert) {}
  ~ListBandPresentation();
  bool releaseDetachedRows(DetachedRows& rows);
  static bool deliver(std::unique_ptr<ListBandPresentation> frame, PresentationSource::Use use, void* context,
                      DetachedRows* serial);
  bool prepare(const XpUiPaint& source, Freeze freeze, bool allowOutputInversion = false);
  bool collect(const XpUiPaint& source, bool allowOutputInversion = false);
  bool freezeResources(Freeze freeze, void* owner);
  bool prepareRaster(Raster paint, void* owner, Release release, uint8_t* sharedStrip = nullptr);
  bool paintRows(uint8_t* dest, int first, int rows);
  bool install(bool replacePendingBaseline = false);
  static uint32_t feed(void*, uint8_t*, uint16_t, uint16_t);
  uint8_t* strip() const { return borrowedStrip ? borrowedStrip : scratch.get(); }
  void accountUnderlay(size_t bytes) { underlayPlanBytes = bytes; }
  unsigned bands() const { return calls; }
  size_t planBytes() const { return 100 * (listPlan != nullptr) + 10 * popupCount + underlayPlanBytes; }
  void publishRecord() { CHECK(!recording); }
  static inline bool popupsDeferred, taken;
  static bool outlivesRoute() { std::abort(); }
  static bool popup(void*, const PopupRequest&);
  static const DetachedRows::Operations WITHOUT_POPUPS;
  void lendRows(PresentationSource::Use use, void* context);

  // Only a list with a receipt restores or submits popups. The XTC page has none.
  bool restorePopups() { std::abort(); }
  bool submitPopup(const PopupRequest&) { std::abort(); }
  bool operationSignature(uint32_t&) const { return false; }
  bool screenHeader(const XpUiCommand&, XpUiRect, const char*, const char*, bool) { std::abort(); }
  bool stamp(Paint, void*, const XpUiCommand&, XpUiRect) { std::abort(); }

  // Doubles of the recorder.
  bool record(OwnedPlan& plan, uint32_t seed, bool clear = false) {
    auto next = makeUniqueNoThrow<XpUiPlan>(seed, clear);
    if (!next) return false;
    plan.reset(next.release());
    return true;
  }
  bool text(const XpUiCommand& c, XpUiRect clip, const char* value) {
    return drawText(c, value, clip.w, clip.h, listPlan->seed);
  }
  bool recordList(Freeze freeze, void* owner) {
    if (!record(listPlan, 77, true)) return false;
    fontGeneration = fontTableGeneration.load();
    for (unsigned i = 1; i < scene.command_count; ++i) {
      const auto& c = scene.commands[i];
      CHECK(c.kind == XP_UI_TEXT_HANDLE);
      if (!resources.resource_valid(resources.context, c.resource, c.generation)) return false;
      if (!freeze(owner, *this, c, scene.commands[0].rect)) return false;
    }
    return paintRows(strip(), residentpanel::first(), residentpanel::firstRows());
  }
  bool capturePopup(const Popup& popup, unsigned index) {
    CHECK(popup.kind == Popup::Kind::Message && index < 2);
    trace << " popup " << popup.message << ' ' << popup.value;
    if (fails(counts.popup, script.popup)) return false;
    if (!popupPlans) popupPlans = makeUniqueNoThrow<OwnedPlan[]>(2);
    return popupPlans && record(popupPlans[index], hash(popup.value, popup.message[0]));
  }
};
static_assert(sizeof(ListBandPresentation) == 512);

struct UiPlanMetrics {
  explicit UiPlanMetrics(const void*) {}
  void measureSpace(int) {}
};
struct QrUtils {
  template <class... Args>
  static bool freeze(Args&&...) {
    std::abort();
  }
};
