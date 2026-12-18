// The test includes the shipping entry methods below. Only their resources and
// artwork outcomes are fake. The plans come from the real Rust selector.
#include <xp_ui_boot.h>

#include <algorithm>
#include <cassert>
#include <iostream>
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

struct DetachedRows {
  static constexpr int bandHeight = 2;
  bool forSleep = false, allowChangedSource = false, live = false;
  void reset() {
    if (live) event("release");
    live = false;
  }
  ~DetachedRows() { reset(); }
  bool prepare() {
    if (!live) return false;
    event("prepare");
    if (has("prepare")) reset();
    return live;
  }
  bool releasePixels() {
    if (!live || has("fixed")) return false;
    event("release-pixels");
    return true;
  }
  void swap(DetachedRows& other) { std::swap(live, other.live); }
};
void replaySleepUnderlay() {}
void replacement() {}
struct Source {
  DetachedRows* owner = nullptr;
  void (*replay)() = nullptr;
  bool captureDetachedRows(DetachedRows& rows, bool repeat) const {
    assert(rows.forSleep);
    event(rows.allowChangedSource ? "quick" : repeat ? "repeat" : "once");
    rows.live = !has("capture") && !(entering && has("recapture"));
    return rows.live;
  }
};
struct RenderLock {
  enum class Mode { Try };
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
    event(rows.live ? "page" : "white");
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
void endReaderSleepPage() { event("end-page"); }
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
    event(rows && rows->live ? "overlay-page" : "overlay");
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
      if (!has("bootstrap")) activity.prepareForSleep();
      entering = true;
      if (has("replace")) activity.renderer.source.owner = nullptr;
      if (has("replay")) activity.renderer.source.replay = replacement;
      activity.onEnter();
    }
    std::cout << '\n';
  }
}
