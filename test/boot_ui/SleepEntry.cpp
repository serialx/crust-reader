// The test includes the shipping entry methods below. Only their resources and
// artwork outcomes are fake. The plans come from the real Rust selector.
#include <xp_ui_boot.h>

#include <algorithm>
#include <cassert>
#include <cstring>
#include <iostream>
#include <memory>
#include <optional>
#include <string>
#include <utility>
#include <variant>

#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define LOG_ERR(...) abort()

namespace {
std::string flags;
bool has(const char* name) { return flags.find(std::string(",") + name + ",") != std::string::npos; }
void event(const char* name) { std::cout << name << ' '; }
XpUiSleepPlan before, after;
bool entering;

namespace residentpanel {
constexpr int bandRows = 2;
}
#include "rows.inc"

struct Pixels {
  uint8_t values[3] = {12, 51, 3};
  ~Pixels() { event("release-pixels"); }
};
struct Saved {
  bool quick;
  int opens = 0;
  std::optional<Pixels> pixels;
  ~Saved() {
    pixels.reset();
    event("release");
  }
  static bool prepare(void* raw) {
    auto& saved = *static_cast<Saved*>(raw);
    if (saved.pixels) return true;
    event("prepare");
    ++saved.opens;
    if ((!saved.quick && has("xtc-changed")) || has("prepare") || (saved.opens == 2 && has("second"))) return false;
    saved.pixels.emplace();
    return true;
  }
};
void paint(DetachedRows& rows) {
  const auto* first = rows.band(0, 2);
  assert(first[0] == 12 && first[1] == 51);
  assert(*rows.band(2, 1) == 3);
  event("bands");
}
void replaySleepUnderlay() {}
void replacement() {}
bool captureKeyboard(DetachedRows& rows);
void adoptPixels(DetachedRows& rows) {
  static constexpr DetachedRows::Operations ops{
      [](void* p, int first, int) -> const uint8_t* { return static_cast<Pixels*>(p)->values + first; },
      [](void* p) { delete static_cast<Pixels*>(p); }};
  rows.adopt(new Pixels, ops);
}
struct Source {
  DetachedRows* owner = nullptr;
  void (*replay)() = nullptr;
  bool captureDetachedRows(DetachedRows& rows, bool repeat) const {
    assert(rows.forSleep);
    event(rows.allowChangedSource ? "quick" : repeat ? "repeat" : "once");
    if (has("capture") || (entering && has("recapture"))) return false;
    if (has("keyboard")) return captureKeyboard(rows);
    if (has("fixed")) {
      adoptPixels(rows);
      return true;
    }
    static constexpr DetachedRows::Operations ops{
        [](void* p, int first, int) -> const uint8_t* { return static_cast<Saved*>(p)->pixels->values + first; },
        [](void* p) { delete static_cast<Saved*>(p); }, Saved::prepare,
        [](void* p) { static_cast<Saved*>(p)->pixels.reset(); }};
    auto saved = std::make_unique<Saved>();
    saved->quick = rows.allowChangedSource;
    rows.adopt(saved.release(), ops);
    return true;
  }
};
struct RenderLock {
  enum class Mode { Try };
  static bool heldByCaller() { return !entering; }
  RenderLock() { abort(); }
  explicit RenderLock(Mode) { event("try"); }
  bool ownsLock() const { return !has("busy"); }
  ~RenderLock() {
    if (ownsLock()) event("unlock");
  }
};
struct {
  bool usesBandPath() const { return !has("buffered"); }
  void setInverted(bool value) {
    assert(!value);
    event("normalize");
  }
  void swapIdleResidentSource(bool& parked) {
    assert(parked);
    parked = false;
    event("install");
  }
  void refreshVcom() { event("vcom"); }
} display;
struct GfxRenderer {
  enum Orientation { Portrait, Original };
  Source source;
  Source* displayedSource() { return has("missing") ? nullptr : &source; }
  void publishPresentation(DetachedRows* rows, void (*replay)()) {
    event("publish");
    source = {rows, replay};
  }
  void endSleepUnderlay(DetachedRows&) { event("unpublish"); }
  Orientation getOrientation() const { return Original; }
  void setOrientation(Orientation o) { event(o == Portrait ? "portrait" : "restore"); }
  void invertScreen() { event("invert"); }
  void displayBuffer(int refresh) { event(refresh ? "clean" : "fast"); }
  void displayGrayscaleBase(int) { event("gray"); }
};
// The shipping keyboard recipe owns the image and the detached physical rows.
struct ListBandPresentation {
  struct Receipt {};
};
struct KeyboardEntryActivity {
  ListBandPresentation::Receipt receipt;
  auto* lastKeyboard() { return has("no-receipt") ? nullptr : &receipt; }
};
void* nativeActivity(void* p) { return p; }
struct PresentationRows {
  void* owner;
  bool (*paint)(void*, uint8_t*, int, int);
};
struct PresentationSource {
  using Use = void (*)(void*, PresentationRows&);
};
template <class T>
auto makeUniqueNoThrow() {
  return has("recipe-oom") ? nullptr : std::make_unique<T>();
}
struct Image {
  mutable int opens = 0;
  ~Image() { event("release"); }
};
void* xp_keyboard_last_image(void*) { return has("image-oom") ? nullptr : new Image; }
void xp_keyboard_release_image(void* image) { delete static_cast<Image*>(image); }
bool xp_keyboard_image_rows(const void*, void*);
struct {
  GfxRenderer::Orientation orientation;
  auto getOrientation() const { return orientation; }
  void setOrientation(GfxRenderer::Orientation value) { orientation = value; }
} renderer;
namespace residentpanel {
int stride();
}
#include "keyboard.inc"
bool xp_keyboard_image_rows(const void* image, void* raw) {
  assert(renderer.orientation == GfxRenderer::Original);
  event("prepare");
  const int attempt = ++static_cast<const Image*>(image)->opens;
  if (has("prepare") || (attempt == 2 && has("second"))) return false;
  adoptPixels(static_cast<KeyboardReplay*>(raw)->pixels);
  return true;
}
bool captureKeyboard(DetachedRows& rows) {
  KeyboardEntryActivity keyboard;
  renderer.orientation = GfxRenderer::Original;
  const bool ok = KeyboardReplay::capture(&keyboard, nullptr, nullptr, &rows, true);
  renderer.orientation = GfxRenderer::Portrait;
  return ok;
}
struct SleepStandby {
  bool parked = false;
  ~SleepStandby() {
    if (parked) event("discard");
  }
};
struct SleepBackground {
  DetachedRows& rows;
  bool invert;
  void present(GfxRenderer&) const {
    if (rows) paint(rows);
    event(rows ? "page" : "white");
    event(invert ? "inverse-message" : "message");
  }
};
struct {
  bool lastSleepFromReader;
} APP_STATE;
struct {
  int orientation;
} SETTINGS;
struct ReaderUtils {
  static void applyOrientation(GfxRenderer&, int) { event("reader"); }
};
struct {
  bool isUsbConnected() const { return has("usb"); }
  bool deviceIsX3() const { return has("x3"); }
} gpio;
namespace residentpanel {
int height() { return 3; }
int stride() { return 1; }
}  // namespace residentpanel
struct HalFile {
  bool isOpen() const { return !has("open"); }
  size_t write(const uint8_t*, size_t bytes) {
    event(bytes == 2 ? "full" : "tail");
    return has("short") ? 0 : bytes;
  }
  bool close() {
    event("close");
    return !has("close");
  }
};
struct Frame {
  const uint8_t* logicalBand(int y, int) {
    static const uint8_t band[2]{};
    return y && has("band") ? nullptr : band;
  }
  ~Frame() { event("uninstall"); }
};
struct {
  bool openFileForWrite(const char*, int, HalFile& file) {
    event("open");
    return file.isOpen();
  }
  bool exists(int) const {
    event("exists");
    return has("stale");
  }
  void remove(int) { event("remove"); }
} Storage;
struct {
  void drawPopup(GfxRenderer&, int) { event("popup"); }
} GUI;
void drawSleepPopupPreservingFrame(GfxRenderer&) { event("preserve"); }
struct ReaderPageRegistry {
  struct Page {
    ~Page() { event("end-page"); }
  };
  bool sleeping = false;
  std::unique_ptr<Page> sleep;
  static ReaderPageRegistry* current() {
    static ReaderPageRegistry registry;
    return &registry;
  }
};
#include "release.inc"
void releaseSleepFontCaches(GfxRenderer&) { event("fonts"); }
constexpr int STR_ENTERING_SLEEP = 1, STR_SLEEPING = 2, SLEEP_FRAME_FILE = 3, kSleepClean = 1;
int tr(int id) { return id; }
struct HalDisplay {
  static constexpr int FAST_REFRESH = 0;
};
struct Activity {
  void onEnter() { event("enter"); }
};
bool saveMoon(DetachedRows& underlay) {
  Frame frame;
#include "save.inc"
}
// One directory candidate. The full directory and state traces live in reader_store_parity.
enum class SleepRecentKind { Standard };
bool selectRandomSleepFile(const char*, const char*, SleepRecentKind, std::string& path) {
  event("selection-save");
  path = "/.sleep/a.bmp";
  return true;
}
void delay(unsigned milliseconds) {
  assert(milliseconds == 100);
  event("delay-100");
}
struct SleepActivity : Activity {
  struct Entering {
    DetachedRows previous;
  };
  struct Drawing {
    XpUiSleepPlan plan;
  };
  struct ViewData {
    int subtitle = 0;
    DetachedRows* underlay = nullptr;
  };
  std::variant<Entering, Drawing> state{Entering{}};
  Drawing& drawing() { return std::get<Drawing>(state); }
  GfxRenderer renderer;
  XpUiSleepPlan planForEntry() const {
    event("plan");
    return entering ? after : before;
  }
  bool reserveSleepScreen(SleepStandby& standby, bool dark) {
    event(dark ? "dark" : "light");
    standby.parked = !has("reserve");
    return standby.parked;
  }
  bool paintBootView(XpUiBootView view, XpUiRefresh refresh) { return paintBootView(view, refresh, {}); }
  bool paintBootView(XpUiBootView view, XpUiRefresh refresh, ViewData data) {
    if (view == XP_UI_BOOT_MOON) {
      assert(refresh == XP_UI_NONE && (data.underlay != nullptr) == display.usesBandPath());
      if (data.underlay) paint(*data.underlay);
      event("moon");
      return !has("moon") && (!data.underlay || saveMoon(*data.underlay));
    }
    if (view == XP_UI_BOOT_BLANK) {
      event(refresh == XP_UI_HALF ? "half-blank" : "blank");
      return !has("blank");
    }
    assert(view == XP_UI_BOOT_SLEEP && data.subtitle == STR_SLEEPING);
    event("default");
    return !has("default");
  }
  void renderCustomSleepScreen();
  bool renderCustomSleepBmp(const std::string& path) {
    event(path.c_str());
    return path == "/.sleep/a.bmp" && !has("art");
  }
  bool renderCoverSleepScreen(DetachedRows* rows) {
    event(drawing().plan.overlay_cover ? "cover-overlay" : "cover");
    if (has("cover")) return false;
    if (rows && drawing().plan.overlay_cover) {
      rows->reset();
      if (has("art")) renderDefaultSleepScreen();
    }
    return true;
  }
  void renderTransparentCustomSleepScreen(DetachedRows* rows) {
    event(rows && *rows ? "overlay-page" : "overlay");
    if (rows && *rows && !has("art")) {
      if (!rows->prepare()) return renderDefaultSleepScreen();
      paint(*rows);
    }
    if (has("art")) renderDefaultSleepScreen();
  }
  void prepareForSleep();
  void refreshSleepSource(const XpUiSleepPlan&, DetachedRows&);
  void showQuickSleep(DetachedRows&);
  void prepareSleepArtwork(const XpUiSleepPlan&, SleepStandby&, DetachedRows&, DetachedRows&);
  void onEnter();
  void renderSleepRoute(uint8_t, DetachedRows* = nullptr);
  void renderDefaultSleepScreen();
  void renderLastScreenSleepScreen();
  void renderBlankSleepScreen();
};
}  // namespace

#include "native.inc"

int main() {
  while (std::cin >> flags) {
    auto read = [](XpUiSleepPlan& plan) {
      unsigned value;
      for (auto* field : {&plan.route, &plan.fallback, &plan.preserve_frame, &plan.invert_frame,
                          &plan.normalize_polarity, &plan.dark_default, &plan.release_fonts, &plan.overlay_cover}) {
        if (!(std::cin >> value)) abort();
        *field = value;
      }
    };
    read(before);
    read(after);
    APP_STATE.lastSleepFromReader = has("reader");
    {
      SleepActivity activity;
      entering = false;
      auto& registry = *ReaderPageRegistry::current();
      registry.sleeping = true;
      if (!has("no-page")) registry.sleep = std::make_unique<ReaderPageRegistry::Page>();
      if (!has("bootstrap")) activity.prepareForSleep();
      if (display.usesBandPath() && !has("bootstrap")) assert(!registry.sleeping && !registry.sleep);
      entering = true;
      if (has("replace")) activity.renderer.source.owner = nullptr;
      if (has("replay")) activity.renderer.source.replay = replacement;
      activity.onEnter();
    }
    if (has("keyboard") && !has("buffered")) assert(renderer.orientation == GfxRenderer::Portrait);
    ReaderPageRegistry::current()->sleep.reset();
    std::cout << '\n';
  }
}
