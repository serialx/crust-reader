// Run the frozen native label adapter and the Rust one over the same page, fonts, heap and panel. Each case must
// leave the same ordered trace, pixels, stored labels and published root.
#include <PresentationSource.h>
#include <xp_display.h>
#include <xp_ffi.h>
#include <xp_font_registry.h>
#include <xp_page_paint.h>
#include <xp_ui.h>

#undef NDEBUG
#include <algorithm>
#include <atomic>
#include <bit>
#include <cassert>
#include <climits>
#include <cstdarg>
#include <cstdio>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

#include "components/themes/lyra/Lyra3CoversTheme.h"
#include "components/themes/roundedraff/RoundedRaffTheme.h"

constexpr int UI_12_FONT_ID = 12;
enum class Feed { Full, MissingLast, Reordered, BadStrip, NoRows, TooMany, Below, WrongFirst, WrongFirstRows };
enum class Allow { Normal, NoFrame, WrongWidth, Strip, Scanning, Plane };
struct Fault {
  int denied = 0, badPaint = 0;
  bool install = false, invertLate = false, bumpInstall = false, bumpText = false, reject = false, pin = false,
       end = false, files = false, remember = false, pageRefused = false, pageSilent = false;
  bool sd = false, inverted = false;
  XpScreenPixels admission = XP_FONT_SCREEN_BOUND;
  Feed transfer = Feed::Full;
  Allow target = Allow::Normal;
  size_t underlay = 0;
};

static const char FIRST[] = "first", SECOND[] = "second", THIRD[] = "third";
static char inRam[] = "ram";
static Fault fault;
static ThemeMetrics metrics = BaseMetrics::values;
static std::string trace;
static int allocations, paints, live, orientation, queries;
static uint8_t displayedInk;
extern "C" std::atomic<uint32_t> test_generation;
std::atomic<uint32_t> test_generation{1};
#define fontTableGeneration test_generation

static void log(const char* format, ...) {
  char line[256];
  va_list args;
  va_start(args, format);
  vsnprintf(line, sizeof(line), format, args);
  va_end(args);
  trace += line;
  trace += ' ';
}
static uint32_t digest(uint32_t value, const uint8_t* bytes, size_t size) {
  for (size_t i = 0; i < size; ++i) value = (value ^ bytes[i]) * 16777619;
  return value;
}
static bool take(const char* kind, size_t size = 0) {
  log("%s%zu", kind, size);
  return ++allocations != fault.denied;
}

// Both sides record into this plan. A record names the exact operation that the renderer receives.
struct XpUiPlan {
  std::string calls;
  bool ready = true;
};
extern "C" {
XpUiPlan* xp_ui_plan_create(uint16_t width, uint16_t height, size_t budget) {
  assert(width == residentpanel::width() && height == residentpanel::height() && budget <= 24576);
  return take("P", budget) && budget >= 100 ? new XpUiPlan : nullptr;
}
void xp_ui_plan_drop(XpUiPlan* plan) { delete plan; }
size_t xp_ui_plan_bytes(const XpUiPlan* plan) { return plan->calls.size(); }
bool xp_ui_plan_ready(const XpUiPlan* plan) { return plan && plan->ready; }
bool xp_ui_plan_replay(const XpUiPlan* plan, const XpGlyphTarget* t) {
  if (!plan) return false;  // A refused label leaves its slot empty.
  assert(t->strip == 1 && t->width == residentpanel::width() && t->height == residentpanel::height() &&
         t->stride == residentpanel::stride() && t->bufferLen == uint32_t(t->stride * t->rows) && !t->plane &&
         !t->scanning && !t->absolute && t->clip.right == 77);
  log("replay[%s]@%d+%d/%d", plan->calls.c_str(), t->originY, t->rows, t->orientation);
  const auto ink = digest(t->originY, reinterpret_cast<const uint8_t*>(plan->calls.data()), plan->calls.size());
  for (uint32_t i = 0; i < t->bufferLen; i += 7) t->buffer[i] = t->buffer[i] * 3 + uint8_t(ink >> (i & 7));
  return ++paints != fault.badPaint;
}
bool xp_font_files_begin(const XpLoadedFonts*) {
  log("files");
  return !fault.files;
}
void xp_font_files_cancel(const XpLoadedFonts*) { log("cancel"); }
bool xp_font_screen_pin_resident(const XpLoadedFonts*) {
  log("pin");
  return !fault.pin;
}
bool xp_font_screen_end(const XpLoadedFonts*) {
  log("end");
  return !fault.end;
}
XpScreenPixels xp_font_screen_load_pixels(const XpLoadedFonts*, uint8_t mode, XpUiPlan* plan) {
  log("load%d%c", mode, plan ? '+' : '-');
  if (!plan) return XP_FONT_SCREEN_FAILED;
  if (fault.admission == XP_FONT_SCREEN_RELOADED) ++test_generation;
  return fault.admission;
}
bool xp_font_screen_page_pixels(const XpLoadedFonts*, int32_t, const char*, uint8_t) { return true; }

// The geometry crate also links the asset heap. Labels must not use it.
void* xp_assets_platform_alloc(size_t, uint32_t) { abort(); }
void* xp_assets_platform_realloc(void*, size_t, uint32_t) { abort(); }
void xp_assets_platform_free(void*) { abort(); }

int test_width(const char* text, int bold) {
  log("W%d/%d", bold, orientation);
  return int(strlen(text)) * 11 + orientation;
}
int test_line() {
  log("H");
  return 23;
}
void test_shape(XpUiPlan* plan, char kind, int x, int y, int w, int h, int width, int paint) {
  char line[80];
  snprintf(line, sizeof(line), " %c %d %d %d %d %d %d", kind, x, y, w, h, width, paint);
  plan->calls += line;
}
void test_text(XpUiPlan* plan, int font, int x, int y, const char* text, int bold, int black) {
  char line[80];
  snprintf(line, sizeof(line), " T%d %d %d %s %d %d", font, x, y, text, bold, black);
  plan->calls += line;
  if (fault.bumpText) ++test_generation;
  if (fault.reject) plan->ready = false;
}
bool test_sd() { return fault.sd; }
bool test_flash(const char* text) { return text != inRam; }
int test_orientation() { return orientation; }
void test_turn(uint8_t next) { orientation = next; }
void test_target(XpGlyphTarget* out) {
  *out = {};
  out->width = residentpanel::width() - (fault.target == Allow::WrongWidth ? 8 : 0);
  out->height = residentpanel::height();
  out->stride = residentpanel::stride();
  out->orientation = orientation;
  out->clip.right = 77;
  out->strip = fault.target == Allow::Strip;
  out->scanning = fault.target == Allow::Scanning;
  out->plane = fault.target == Allow::Plane;
}
bool test_inverted() { return fault.inverted != (fault.invertLate && queries++ > 0); }
void test_facts(int32_t* out) {
  const auto& m = metrics;
  const int32_t values[] = {orientation & 1 ? 792 : 528,
                            orientation & 1 ? 528 : 792,
                            std::bit_cast<int32_t>(m.popupTopOffsetRatio),
                            m.popupMarginX,
                            m.popupMarginY,
                            m.popupFrameThickness,
                            m.popupCornerRadius,
                            m.popupTextBaselineOffsetY,
                            m.popupTextBold,
                            m.popupTextInverted,
                            m.popupProgressBarHeight,
                            m.popupProgressDrawOutline,
                            m.popupProgressClampPercent,
                            m.popupProgressFillInverted,
                            m.popupProgressOutlineInverted};
  std::copy(std::begin(values), std::end(values), out);
}
extern const int32_t test_admissions[4];
const int32_t test_admissions[4] = {XP_FONT_SCREEN_FAILED, XP_FONT_SCREEN_RELOADED, XP_FONT_SCREEN_BOUND,
                                    XP_FONT_SCREEN_DEGRADED};
void test_log(int severity, const char* text) { log("log%d:%s", severity, text); }
}

static XpDisplaySource* active;
extern "C" bool test_source(XpDisplaySource* source) {
  if (!source) {
    log("uninstall");
    active = nullptr;
    return true;
  }
  log("install%d/%u/%d", source->rows, unsigned(source->capacity), source->width);
  assert(source->struct_size == sizeof(XpDisplaySource));
  if (fault.bumpInstall) ++test_generation;
  if (fault.install) return false;
  active = source;
  return true;
}
extern "C" void freeink_x3_abandon_band() { log("abandon"); }

// The refresh reads the source as each panel driver does.
extern "C" void test_refresh() {
  log("refresh");
  assert(active);
  const int height = residentpanel::height(), first = residentpanel::first();
  std::vector<std::pair<int, int>> bands;
  if (residentpanel::forward())
    for (int y = 0; y < height; y += 80) bands.push_back({y, std::min(80, height - y)});
  else
    for (int y = first; y >= 0; y -= 80) bands.push_back({y, std::min(80, height - y)});
  auto* scratch = active->scratch;
  switch (fault.transfer) {
    case Feed::Full:
      break;
    case Feed::MissingLast:
      bands.pop_back();
      break;
    case Feed::Reordered:
      std::swap(bands[1], bands[2]);
      break;
    case Feed::BadStrip:
      break;
    case Feed::NoRows:
      bands[1].second = 0;
      break;
    case Feed::TooMany:
      bands[1].second = 81;
      break;
    case Feed::Below:
      bands[1].first = height - 8;
      break;
    case Feed::WrongFirst:
      std::swap(bands[0], bands[1]);
      break;
    case Feed::WrongFirstRows:
      --bands[0].second;
      break;
  }
  for (size_t i = 0; i < bands.size(); ++i) {
    auto [y, rows] = bands[i];
    auto* dest = fault.transfer == Feed::BadStrip && i == 1 ? scratch + 1 : scratch;
    const auto rc = active->paint(active->ctx, dest, y, rows);
    log("band%d+%d=%u:%x", y, rows, rc, rc ? 0 : digest(1, dest, rows * residentpanel::stride()));
    if (rc) break;
  }
}

enum class Color { White, Black };
namespace EpdFontFamily {
enum Style { REGULAR, BOLD };
}
class GfxRenderer {
 public:
  enum Orientation { Portrait };
  enum Plane { BW };
  Orientation getOrientation() const { return Orientation(orientation); }
  void setOrientation(Orientation next) { orientation = next; }
  XpUiPlan* plan = nullptr;
  struct RecordScope {
    GfxRenderer& renderer;
    RecordScope(GfxRenderer& r, XpUiPlan& p) : renderer(r) { r.plan = &p; }
    ~RecordScope() { renderer.plan = nullptr; }
  };
  const GfxRenderer& getFontMap() const { return *this; }
  const XpLoadedFonts* raw() const {
    static XpLoadedFonts fonts{};
    return &fonts;
  }
  bool isSdCardFont(int) const { return fault.sd; }
  int getScreenWidth() const { return orientation & 1 ? 792 : 528; }
  int getScreenHeight() const { return orientation & 1 ? 528 : 792; }
  int getTextWidth(int, const char* text, int bold) const { return test_width(text, bold); }
  int getLineHeight(int) const { return test_line(); }
  void fillRect(int x, int y, int w, int h, bool black) const { test_shape(plan, 'F', x, y, w, h, 0, !black); }
  void fillRoundedRect(int x, int y, int w, int h, int radius, Color ink) const {
    test_shape(plan, 'F', x, y, w, h, radius, ink != Color::Black);
  }
  void drawRect(int x, int y, int w, int h, int stroke, bool black) const {
    test_shape(plan, 'S', x, y, w, h, stroke, !black);
  }
  void drawText(int font, int x, int y, const char* text, bool black, int bold) const {
    test_text(plan, font, x, y, text, bold, black);
  }
  void pageTarget(XpPageTarget& out, bool) { test_target(&out.glyphs); }
  void publishPresentation(void* owner, PresentationSource::Replay replay);
} renderer;
struct HalDisplay {
  bool isInverted() const { return test_inverted(); }
  bool setResidentTextSource(XpDisplaySource* source, bool = false) { return test_source(source); }
  void abandonResidentText() { freeink_x3_abandon_band(); }
  bool supportsProgressWindow() const { return test_uc8279(); }
  static bool test_uc8279() { return residentpanel::forward(); }
} display;
extern "C" bool test_uc8279() { return HalDisplay::test_uc8279(); }
extern "C" bool xp_native_x4_resident_bands() { return residentpanel::width() == 800; }
extern "C" bool xp_native_uc8179_resident_bands() { return residentpanel::width() == 800 && !residentpanel::forward(); }
struct UITheme {
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  const ThemeMetrics& getMetrics() const { return metrics; }
};
struct OptionPopup {
  void paintFrozen(GfxRenderer&, int) const { assert(false); }
  void paintFrozenDialog(GfxRenderer&, int) const { assert(false); }
};
struct SavedOptionDialog {
  void paint(GfxRenderer&, int, bool = true) const { assert(false); }
};
struct ListBandPresentation;
template <class T, class... Args>
std::unique_ptr<T> makeUniqueNoThrow(Args&&... args) {
  if constexpr (std::is_same_v<T, uint8_t[]>) {
    if (!take("strip", (args + ...))) return {};
    auto strip = std::make_unique<T>(args...);
    memset(strip.get(), 0xa5, (args + ...));
    return strip;
  } else if constexpr (std::is_array_v<T>) {
    if (!take("plans", (args + ...))) return {};
    return std::make_unique<T>(args...);
  } else {
    if (!take(std::is_same_v<T, ListBandPresentation> ? "frame" : "owner")) return {};
    return std::make_unique<T>(std::forward<Args>(args)...);
  }
}
#define LOG_ERR(tag, ...) nativeLog(1, __VA_ARGS__)
#define LOG_INF(tag, ...) nativeLog(2, __VA_ARGS__)
static void nativeLog(int severity, const char* format, ...) {
  char line[128];
  va_list args;
  va_start(args, format);
  vsnprintf(line, sizeof(line), format, args);
  va_end(args);
  test_log(severity, line);
}
static bool esp_ptr_in_drom(const void* p) { return test_flash(static_cast<const char*>(p)); }
#include "native.inc"

// The page below the labels. Its table reports each call that the labels make.
struct Page {
  ReaderActionLabels labels;
  bool rust = false, canRelease = true;
  uint8_t ink = 0x3c;
};
static void fill(uint8_t* out, int first, int count, uint8_t ink) {
  for (int i = 0; i < count * residentpanel::stride(); ++i) out[i] = ink ^ uint8_t(first) ^ uint8_t(i);
}
struct DetachedPage {
  std::vector<uint8_t> strip;
  uint8_t ink;
};
extern "C" bool test_page(void* raw, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
  auto& page = *static_cast<Page*>(raw);
  log("page%d%d", out != nullptr, repeat);
  if (fault.pageRefused) return false;
  if (!out) {
    if (fault.pageSilent) return true;
    PresentationRows rows{&page, [](void* p, uint8_t* dest, int first, int count) {
                            log("paint%d+%d", first, count);
                            fill(dest, first, count, static_cast<Page*>(p)->ink);
                            return ++paints != fault.badPaint;
                          }};
    use(context, rows);
    return true;
  }
  log("changed%d", out->allowChangedSource);
  static constexpr auto band = [](void* p, int first, int count) -> const uint8_t* {
    auto& self = *static_cast<DetachedPage*>(p);
    log("under%d+%d", first, count);
    fill(self.strip.data(), first, count, self.ink);
    return ++paints != fault.badPaint ? self.strip.data() : nullptr;
  };
  static constexpr auto release = [](void* p) {
    log("release");
    delete static_cast<DetachedPage*>(p);
  };
  static constexpr auto bytes = [](void*) { return fault.underlay; };
  static constexpr DetachedRows::Operations once{band, release, nullptr, nullptr, nullptr, bytes};
  static constexpr DetachedRows::Operations twice{band,
                                                  release,
                                                  [](void*) {
                                                    log("prepare");
                                                    return ++paints != fault.badPaint;
                                                  },
                                                  [](void*) { log("pixels"); },
                                                  nullptr,
                                                  bytes};
  out->adopt(new DetachedPage{std::vector<uint8_t>(80 * 100), page.ink}, repeat && page.canRelease ? twice : once);
  return true;
}
extern "C" bool test_remember(void* raw, const ReaderActionLabels* next) {
  log("remember");
  if (fault.remember) return false;
  static_cast<Page*>(raw)->labels = *next;
  return true;
}
extern "C" void test_labels(void* raw, ReaderActionLabels* out) { *out = static_cast<Page*>(raw)->labels; }
extern "C" bool test_rust_root(void*, PresentationSource::Use, void*, DetachedRows*, bool);
extern "C" size_t test_owner_bytes(bool frame);
static bool nativeRoot(void* owner, PresentationSource::Use use, void* context, DetachedRows* out, bool repeat) {
  return ReaderActionPresentation::replay(
      renderer, {owner, nativeRoot}, test_page, static_cast<Page*>(owner)->labels,
      [](void* p, const ReaderActionLabels& next) { return test_remember(p, &next); }, use, context, out, repeat);
}
void GfxRenderer::publishPresentation(void* owner, PresentationSource::Replay replay) {
  assert(replay == (static_cast<Page*>(owner)->rust ? test_rust_root : nativeRoot));
  log("publish");
}
extern "C" bool xp_native_reader_source(void* raw, uint8_t operation) {
  assert(operation == 1);
  const auto& root = *static_cast<const PresentationSource*>(raw);
  renderer.publishPresentation(root.owner, root.replay);
  return true;
}

extern "C" bool test_allocate(size_t bytes) {
  ++live;
  if (bytes == test_owner_bytes(true)) return take("frame");
  if (bytes == test_owner_bytes(false)) return take("owner");
  if (bytes == size_t(residentpanel::bandBytes())) return take("strip", bytes);
  assert(bytes == 2 * sizeof(size_t) || bytes == 3 * sizeof(size_t));
  return take("plans", bytes / sizeof(size_t) - 1);
}
extern "C" void test_free(bool refused) {
  --live;
  (void)refused;
}

struct Request {
  const char* message = nullptr;
  int progress = 0;
  bool options = false;
  int shift = 0;  // Move one field of the box that the caller drew.
};
struct Case {
  ReaderActionLabels labels;
  std::vector<Request> requests;
  Fault fault;
  bool detached = false, repeat = false, canRelease = true, changed = false;
};
static const uint8_t none = ReaderActionLabels::noProgress;

static std::string run(const Case& test, bool rust) {
  fault = test.fault;
  trace.clear();
  allocations = paints = queries = 0;
  orientation = 1;
  test_generation = 1;
  active = nullptr;
  Page page{test.labels, rust, test.canRelease};
  const auto root = rust ? test_rust_root : nativeRoot;
  std::vector<uint8_t> strip(80 * 100);
  if (!test.detached) {
    struct Visit {
      const Case& test;
      std::vector<uint8_t>& strip;
    } visit{test, strip};
    const bool ok = root(
        &page,
        [](void* p, PresentationRows& rows) {
          auto& [test, strip] = *static_cast<Visit*>(p);
          assert(!rows.redrawScratch && rows.popup);
          auto paint = [&](int first, int count) {
            const bool ok = rows.paintRows(strip.data(), first, count);
            log("rows%d:%x", ok, ok ? digest(1, strip.data(), count * residentpanel::stride()) : 0);
          };
          paint(160, 80);
          if (test.labels.messages[0]) {
            for (auto [first, count] : {std::pair{-1, 8}, {0, 0}, {residentpanel::height() - 8, 16}, {0, -8}})
              paint(first, count);
            log("null%d", rows.paintRows(nullptr, 0, 8));
          }
          for (const auto& request : test.requests) {
            const char* shown = test.labels.messages[1] ? test.labels.messages[1] : test.labels.messages[0];
            auto box = BaseTheme::popupBounds(renderer, shown ? shown : FIRST);
            if (request.shift) ++(box.*std::array{&Rect::x, &Rect::y, &Rect::width, &Rect::height}[request.shift - 1]);
            const PopupRequest popup{request.message, box, request.progress, [](const GfxRenderer&) { test_refresh(); },
                                     request.options ? reinterpret_cast<const OptionPopup*>(8) : nullptr};
            log("popup%d", rows.popup(rows.owner, popup));
            paint(80, 80);
          }
        },
        &visit, nullptr, false);
    log("visit%d", ok);
  } else {
    DetachedRows rows;
    rows.allowChangedSource = test.changed;
    const bool ok = root(&page, nullptr, nullptr, &rows, test.repeat);
    log("detach%d%d", ok, bool(rows));
    auto paint = [&] {
      for (auto [first, count] : {std::pair{residentpanel::first(), residentpanel::firstRows()}, {0, 80}}) {
        const auto* band = rows.band(first, count);
        log("%x", band ? digest(1, band, count * residentpanel::stride()) : 0);
      }
    };
    if (rows) {
      // Another screen can use another orientation. The labels keep that of the page.
      orientation = 2;
      log("release%d all%d scratch%d bytes%zu", rows.canReleasePixels(), rows.allBandsPrepared(),
          rows.redrawScratch() != nullptr, rows.planBytes());
      log("ready%d", rows.prepare());
      if (rows) paint();
      for (int round = 0; round < 2 && rows && rows.releasePixels(); ++round) {
        log("bytes%zu", rows.planBytes());
        log("again%d", rows.prepare());
        assert(orientation == 2);
        if (rows) paint();
      }
    }
    rows.reset();
  }
  log("saved[%s %d|%s %d]", page.labels.messages[0] ? page.labels.messages[0] : "", page.labels.progress[0],
      page.labels.messages[1] ? page.labels.messages[1] : "", page.labels.progress[1]);
  assert(!active && !live);
  return trace;
}

static unsigned cases;
static size_t published, refused, refreshed;
static std::string compare(const Case& test) {
  const auto native = run(test, false), rust = run(test, true);
  if (native != rust) {
    std::cerr << "native: " << native << "\nrust:   " << rust << '\n';
    exit(1);
  }
  ++cases;
  published += native.find("publish") != std::string::npos;
  refreshed += native.find("refresh") != std::string::npos;
  refused += native.find("popup0") != std::string::npos;
  return native;
}
static bool has(const std::string& text, const char* part) { return text.find(part) != std::string::npos; }

// The theme only moves the boxes. One theme per panel runs every fault.
static bool everyFault;
static std::vector<Fault> faults() {
  std::vector<Fault> all(1);
  if (!everyFault) return all;
  auto add = [&](auto set) {
    Fault f;
    set(f);
    all.push_back(f);
  };
  for (int n = 1; n <= 12; ++n) add([&](Fault& f) { f.denied = n; });
  for (int n = 1; n <= 14; ++n) add([&](Fault& f) { f.badPaint = n; });
  for (auto field :
       {&Fault::install, &Fault::invertLate, &Fault::bumpInstall, &Fault::bumpText, &Fault::reject, &Fault::pin,
        &Fault::end, &Fault::files, &Fault::remember, &Fault::pageRefused, &Fault::pageSilent, &Fault::inverted})
    add([&](Fault& f) { f.*field = true; });
  for (int n = 1; n <= int(Feed::WrongFirstRows); ++n) add([&](Fault& f) { f.transfer = Feed(n); });
  for (int n = 1; n <= int(Allow::Plane); ++n) add([&](Fault& f) { f.target = Allow(n); });
  for (auto admission : {XP_FONT_SCREEN_FAILED, XP_FONT_SCREEN_RELOADED, XP_FONT_SCREEN_DEGRADED})
    add([&](Fault& f) { f.admission = admission; });
  // The page may hold a part of the composite budget. Check each side of every limit.
  for (size_t bytes : {1, 24000, 24300, 24400, 24450, 24500, 24535, 24536, 24537, 24544, 24551, 24552, 24553, 24559,
                       24560, 24561, 24575, 24576, 40000})
    add([&](Fault& f) { f.underlay = bytes; });
  const auto resident = all;
  for (auto f : resident) {
    f.sd = true;
    all.push_back(f);
  }
  return all;
}

static void live_cases() {
  const std::vector<ReaderActionLabels> labels{
      {},
      {{FIRST}, {none, none}},
      {{FIRST}, {0, none}},
      {{FIRST}, {100, none}},
      {{FIRST, SECOND}, {70, none}},
      {{FIRST, SECOND}, {none, 40}},
  };
  const std::vector<std::vector<Request>> requests{
      {},
      {{SECOND}},
      {{inRam}},
      {{SECOND, 0, true}},
      {{nullptr, -1}},
      {{nullptr, 0}},
      {{nullptr, 39}},
      {{nullptr, 40}},
      {{nullptr, 100}},
      {{nullptr, 101}},
      {{nullptr, 50, false, 1}},
      {{nullptr, 50, false, 2}},
      {{nullptr, 50, false, 3}},
      {{nullptr, 50, false, 4}},
      {{SECOND}, {nullptr, 50}},
      {{nullptr, 60}, {THIRD}},
  };
  for (const auto& l : labels)
    for (const auto& r : requests)
      for (const auto& f : faults()) compare({l, r, f});

  // Name the rules that the traces above must contain.
  const ReaderActionLabels one{{FIRST}, {none, none}}, two{{FIRST, SECOND}, {70, 40}};
  assert(has(compare({{}, {{FIRST}}, {}}), "saved[first 255| 255]"));
  assert(has(compare({one, {{SECOND}}, {}}), "publish log2:Reader action popup bands="));
  assert(has(compare({two, {{THIRD}}, {}}), "popup0"));
  assert(has(compare({two, {{nullptr, 40}}, {}}), "publish"));
  assert(has(compare({two, {{nullptr, 39}}, {}}), "popup0"));
  Fault partial;
  partial.transfer = Feed::MissingLast;
  const auto interrupted = compare({two, {{nullptr, 41}}, partial});
  assert(has(interrupted, "popup1") && !has(interrupted, "remember") && has(interrupted, "saved[first 70|second 40]"));
  Fault forgotten;
  forgotten.remember = true;
  const auto kept = compare({two, {{nullptr, 41}}, forgotten});
  assert(has(kept, "remember") && !has(kept, "publish"));
  const auto ram = compare({one, {{inRam}}, {}});
  assert(has(ram, "refresh") && !has(ram, "remember") && !has(ram, "publish"));
  assert(!has(compare({one, {{SECOND, 0, true}}, {}}), "refresh"));
}

static void detached_cases() {
  const std::vector<ReaderActionLabels> labels{
      {}, {{FIRST}, {none, none}}, {{FIRST}, {100, none}}, {{FIRST, SECOND}, {70, 0}}};
  for (const auto& l : labels)
    for (const auto& f : faults())
      for (int flags = 0; flags < 8; ++flags)
        compare({l, {}, f, true, bool(flags & 1), bool(flags & 2), bool(flags & 4)});
  const ReaderActionLabels two{{FIRST, SECOND}, {70, 40}};
  // A bare page keeps its own table. Labels add one owner, frame and strip above it.
  assert(!has(compare({{}, {}, {}, true, true}), "strip"));
  const auto twice = compare({two, {}, {}, true, true});
  assert(has(twice, "owner0 page11 changed0 prepare frame0 strip") && has(twice, "again1"));
  assert(has(compare({two, {}, {}, true, true, false}), "release0"));
}

int main() {
  for (const auto& theme :
       {BaseMetrics::values, LyraMetrics::values, Lyra3CoversMetrics::values, RoundedRaffMetrics::values}) {
    metrics = theme;
    everyFault = !cases;
    using enum BoardConfig::DisplayController;
    for (auto [width, height, controller] : {std::tuple{792, 528, UC8253}, {800, 480, UC8279}, {800, 480, UC8179}}) {
      BoardConfig::ACTIVE.displayWidth = width;
      BoardConfig::ACTIVE.displayHeight = height;
      BoardConfig::ACTIVE.displayController = controller;
      live_cases();
      detached_cases();
    }
    everyFault = false;
  }
  assert(published > 1000 && refused > 1000 && refreshed > published);
  printf("%u reader label cases matched: %zu published, %zu refreshed, %zu refused\n", cases, published, refreshed,
         refused);
}
