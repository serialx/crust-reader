// Platform leaves for the concrete section, footer capture/replay and navigation handoff.
#include <algorithm>
#include <array>
#include <atomic>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <functional>
#include <memory>
#include <mutex>
#include <semaphore>
#include <thread>
#include <vector>

namespace {
std::mutex renderMutex;
std::binary_semaphore writerQueued{0}, releaseWriter{0}, nextFrameYielded{0};
thread_local bool holdWriter = false;
thread_local bool renderLocked = false;
struct RenderLock {
  std::unique_lock<std::mutex> guard;
  RenderLock() : guard(renderMutex, std::defer_lock) {
    if (holdWriter) {
      writerQueued.release();
      releaseWriter.acquire();
    }
    guard.lock();
    renderLocked = true;
  }
  ~RenderLock();
};
struct CrossPointSettings {
  enum UI_THEME { CLASSIC, LYRA, THREE, ROUNDED };
  uint8_t uiTheme{};
  uint8_t screenInverted{};
  void saveToFile() {}
} SETTINGS;
struct Rect {
  int x, y, w, h;
};
using XpUiRect = Rect;
struct XpUiCommand {
  unsigned resource;
  Rect rect;
};
struct GfxRenderer {
  enum Orientation { Portrait, LandscapeClockwise, PortraitInverted, LandscapeCounterClockwise };
  std::array<int, 2> full{}, replay{};
  std::array<int, 2>* pixels{};
  Orientation getOrientation() const { return Portrait; }
  int getScreenWidth() const { return 1; }
  int getScreenHeight() const { return 2; }
  std::array<int, 4> getClipRect() const { return {}; }
  void setClipRect(int, int, int, int) {}
} renderer;
struct Theme {
  int kind;
  int homeThemeKind() const { return kind; }
  void drawButtonHints(GfxRenderer& r, const char*, const char*, const char*, const char*) const {
    (*r.pixels)[1] = kind;
  }
};
bool borrowed;
struct UITheme {
  static UITheme& getInstance() {
    static UITheme self;
    return self;
  }
  std::atomic<bool> changingTheme{false};
  std::unique_ptr<Theme> current = std::make_unique<Theme>(0);
  void setTheme(CrossPointSettings::UI_THEME value) {
    if (borrowed) {
      std::fputs("theme invalidation during footer borrow (before destruction)\n", stderr);
      std::_Exit(42);
    }
    assert(renderLocked && changingTheme.load());
    current = std::make_unique<Theme>(value);
  }
  void reload() { setTheme(static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme)); }
  void changeTheme(CrossPointSettings::UI_THEME);
#include "pending.inc"
};
RenderLock::~RenderLock() {
  if (holdWriter) assert(!UITheme::getInstance().changingTheme.load());
  renderLocked = false;
}
#include "request.inc"
#define GUI (*UITheme::getInstance().current)
struct PreparedHeader {
  int kind;
  void capture(GfxRenderer&, Rect, const char*, const char*, bool) { kind = GUI.homeThemeKind(); }
  void paint(GfxRenderer& r) { (*r.pixels)[0] = kind; }
};
struct Labels {
  const char *btn1{}, *btn2{}, *btn3{}, *btn4{};
};
struct SimpleScreenPresentation {
  GfxRenderer& renderer;
  unsigned headerId = 1, footerId = 2;
  bool headerCaptured{}, buffered{}, headerBackButton{}, portraitFooterClip{};
  const char *headerTitle = "Display", *headerSubtitle{};
  std::unique_ptr<PreparedHeader> header = std::make_unique<PreparedHeader>();
  struct {
    void* owner{};
    Labels labels(void*) const { return {}; }
  } footer;
  const Theme* footerTheme{};
  Labels hints;
  void paintChrome(const XpUiCommand&, XpUiRect);
};
#include "paint.inc"

struct Popup {
  std::atomic<bool> active{};
  std::atomic<int> selectedIndex{};
  std::vector<int> ownedStrings{0, 1, 2, 3};
  int pendingScroll = 0;
  bool followSelection = false;
  std::function<void(int)> onSelectCallback;
  bool processRender(GfxRenderer&, int) { return active; }
  bool processOver(GfxRenderer&, int, const void*) { return active; }
#include "buttons.inc"
};
struct SettingsUiActivity {
  std::function<void()> paint;
  void render(RenderLock&&) { paint(); }
};
struct SettingsActivity : SettingsUiActivity {
  std::atomic<bool> entryReady{true};
  GfxRenderer& renderer;
  Popup optionPopup;
  int mappedInput{};
  explicit SettingsActivity(GfxRenderer& r) : renderer(r) {}
  void resetUi() {}
  void rebuildSettings() {}
  void syncQuickResumeTimeoutForSleepScreen(bool, bool) {}
  void applyUiSettingChange(uint8_t CrossPointSettings::*);
  void render(RenderLock&&);
  void choose(int next) {
    auto valuePtr = &CrossPointSettings::uiTheme;
    const bool sleepScreenChanged = false, quickResumeTimeoutChanged = false;
#include "confirm.inc"
    optionPopup.selectedIndex = next;
    optionPopup.active = true;
    assert(optionPopup.handleButtons(false, false, true, false, [] {}));
  }
} section(renderer);
#define FREEINK_UC8253_RESIDENT_ONLY 1
#include "section.inc"

// Run a single iteration of the production render task.
struct EndFrame {};
void registerLogRenderTask() {}
void vTaskDelay(int ticks) {
  assert(ticks == 1);
  nextFrameYielded.release();
  // Suspend this draw until the edit completes, as on a tick boundary.
  while (UITheme::getInstance().changingTheme.load()) std::this_thread::yield();
}
void drainLogs() { throw EndFrame{}; }
constexpr int pdTRUE = 1, portMAX_DELAY = 100;
uint32_t ulTaskNotifyTake(int, int) { return 1; }
namespace HalPowerManager {
struct Lock {};
}  // namespace HalPowerManager
struct {
  void setInverted(bool) {}
} display;
struct XpAppRenderToken {
  RenderLock* lock;
};
void xp_app_render(XpAppRenderToken* token) { section.render(std::move(*token->lock)); }
using TaskHandle_t = void*;
int activityManagerSpinlock;
void taskENTER_CRITICAL(int*) {}
void taskEXIT_CRITICAL(int*) {}
constexpr int eIncrement = 1;
void xTaskNotify(void*, int, int) {}
struct ActivityManager {
  std::mutex* renderingMutex = &renderMutex;
  TaskHandle_t waitingTaskHandle{};
  void renderRequested(XpAppRenderToken* token, uint32_t requests) {
    assert(requests == 1);
    xp_app_render(token);
  }
  void renderTaskLoop();
} activityManager;
#include "frame.inc"
int xSemaphoreTake(std::mutex* mutex, int) {
  mutex->lock();
  return pdTRUE;
}
#include "lock_function.inc"
struct {
  void* (*render_lock)();
} runtime;
std::thread writer;
void render(int expected, bool edit) {
  section.paint = [&] {
    SimpleScreenPresentation frame{renderer};
    renderer.full.fill(-1);
    renderer.replay.fill(-1);
    const XpUiRect bounds{0, 0, 1, 2};
    renderer.pixels = &renderer.full;
    frame.paintChrome({1, bounds}, bounds);
    frame.paintChrome({2, bounds}, bounds);
    borrowed = true;
    if (edit) {
      writer = std::thread([] {
        holdWriter = true;
        section.choose(1);
      });
      writerQueued.acquire();
      // The confirmed popup closed before the writer waited for this frame.
      // A late Confirm must neither reapply the choice nor enqueue a repaint.
      assert(UITheme::getInstance().themeChangePending());
      assert(!section.optionPopup.active.load());
      assert(!section.optionPopup.handleButtons(false, false, true, false, [] { std::abort(); }));
      assert(SETTINGS.uiTheme == 1 && GUI.kind == expected);
    }
    frame.buffered = true;
    renderer.pixels = &renderer.replay;
    frame.paintChrome({1, bounds}, bounds);
    frame.paintChrome({2, bounds}, bounds);
    borrowed = false;
    assert((renderer.full == std::array<int, 2>{expected, expected}));
    assert(renderer.replay == renderer.full);
  };
  try {
    activityManager.renderTaskLoop();
  } catch (EndFrame&) {
    return;
  }
  std::abort();
}
}  // namespace

extern "C" void navigation_lock() { assert(runtime.render_lock() == &renderMutex); }
extern "C" void navigation_unlock() { renderMutex.unlock(); }
extern "C" void child_observes_theme() { assert(GUI.kind == 2); }
extern "C" void test_push(void (*)());

int main() {
#include "lock.inc"
  section.choose(3);
  assert(GUI.kind == 3);
  render(3, true);
  std::thread next([] { render(1, false); });
  nextFrameYielded.acquire();
  releaseWriter.release();
  writer.join();
  next.join();
  assert(GUI.kind == 1);
  test_push([] {
    section.choose(3);
    section.choose(2);
  });
  std::puts("Current frame replayed, queued next frame yielded, latest confirmed theme visible on push");
}
