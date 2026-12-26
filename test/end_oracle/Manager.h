#include "ScreenshotInfo.h"
#include "SettingsSection.h"

#define FREEINK_BAND_ONLY 1
#define FREEINK_UC8253_RESIDENT_ONLY 1
#define ENABLE_SERIAL_CONTROL
#define portMUX_INITIALIZER_UNLOCKED 0
using portMUX_TYPE = int;
using BaseType_t = int;
using TaskHandle_t = const Task*;
constexpr Task handles[] = {Free, Loop, Render, Other};
TaskHandle_t handle(Task id) { return id == Free ? nullptr : &handles[id]; }
using SemaphoreHandle_t = Task*;
constexpr int pdTRUE = 1, portMAX_DELAY = -1, eIncrement = 1;
constexpr int UI_10_FONT_ID = 10;
struct Assertion {};
struct Blocked {};
#undef assert
[[noreturn]] void assertion(const char* expression) {
  trace("assert", digest(expression, strlen(expression)));
  throw Assertion{};
}
#define assert(expr) ((expr) ? (void)0 : assertion(#expr))

void taskENTER_CRITICAL(portMUX_TYPE* spin) {
  if ((*spin)++) std::abort();
  trace("critical.enter", ++critical);
}
void taskEXIT_CRITICAL(portMUX_TYPE* spin) {
  if (--(*spin)) std::abort();
  trace("critical.exit", --critical);
}
TaskHandle_t xTaskGetCurrentTaskHandle() { return handle(task); }
Task* xSemaphoreCreateMutex() { return &holder; }
TaskHandle_t xSemaphoreGetMutexHolder(Task* lock) { return handle(*lock); }
int xQueuePeek(Task* lock, void*, int) { return *lock == Free; }
int xSemaphoreTake(Task* lock, int wait) {
  bool acquired = *lock == Free;
  trace(wait ? "take" : "try", acquired, wait);
  if (acquired) *lock = task;
  return acquired;
}
void xSemaphoreGive(Task* lock) {
  if (*lock != task) std::abort();
  trace("give");
  *lock = Free;
}
void (*trampoline)(void*);
void* context;
int notifications[4];
void xTaskCreatePinnedToCore(void (*fn)(void*), const char*, int stack, void* ctx, int priority, TaskHandle_t* out,
                             int core) {
  trace("create", stack, priority, core);
  trampoline = fn;
  context = ctx;
  *out = handle(Render);
}
void xTaskNotify(TaskHandle_t target, int count, int mode) {
  Task dest = *target;
  trace("notify", dest, count, mode);
  notifications[dest] += count;
}
void registerLogRenderTask() { trace("register.render"); }
void drainLogs() { trace("drain.logs"); }
void vTaskDelay(int ms) { trace("wait.theme", ms); }
uint32_t ulTaskNotifyTake(int clear, int wait);
struct HalPowerManager {
  struct Lock {
    Lock() { trace("power.take", ++powerDepth); }
    ~Lock() { trace("power.give", --powerDepth); }
  };
};
struct UITheme {
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  void reload() { trace("theme"); }
  bool themeChangePending() {
    bool pending = scenario.themeWait > 0;
    if (pending) --scenario.themeWait;
    trace("pending", pending);
    return pending;
  }
};
struct {
  void begin(bool skip) { trace("display", skip); }
  void imageGrayLevels(uint8_t*) { trace("gray"); }
  void setInverted(bool enabled) { trace("invert", enabled); }
  bool usesBandPath() { return scenario.band; }
} display;

struct HalDisplay {
  enum { FAST_REFRESH, HALF_REFRESH, FULL_REFRESH };
};
struct GfxRenderer {
  void begin() { trace("renderer"); }
  void setFontCacheManager(int*) { trace("fonts.cache"); }
  void insertFont(int id, int&) { trace("font", id); }
  XpNativeProvider textProvider() { return {}; }
  int getLineHeight(int) { return 10; }
  void cleanupGrayscaleWithFrameBuffer() { trace("frame.baseline"); }
  void displayBuffer(int mode) { trace("refresh", mode); }
  bool drawUiScene(const XpUiScene& scene, const XpUiPaint*) {
    trace("draw", scene.refresh, scenario.paint);
    return scenario.paint;
  }
} renderer;
struct MappedInputManager {
  enum class Button { Up, Down, Back };
  bool isPressed(Button button) {
    bool result = button == Button::Back ? scenario.back : scenario.recovery;
    trace(button == Button::Back ? "back" : "recovery.sample", int(button), result);
    return result;
  }
  bool isPowerHeld() {
    trace("held", scenario.held);
    return scenario.held;
  }
  void setPowerSuppressed(bool on) { trace("suppress", on); }
} mappedInputManager;
enum class HomeButtonAction { Ignore };
enum class RemoteButton { None };
namespace EpdFontFamily {
enum Style { REGULAR, BOLD };
}
struct XpEpubLeaves {};
XpAppResources& rustAppResources(GfxRenderer&, MappedInputManager&) {
  static XpAppResources resources{};
  return resources;
}
XpEpubLeaves& rustEpubResources(GfxRenderer&, MappedInputManager&) {
  static XpEpubLeaves leaves{};
  return leaves;
}
const XpAppRuntime* hooks;
XpAppStatus xp_app_init(const XpAppPlatform* platform, XpAppCompatibility*) {
  hooks = platform->runtime;
  trace("app.init", !!platform->resources, !!platform->epub);
  return XP_APP_OK;
}
void xp_app_loop() { trace("app.loop"); }
void xp_app_render(XpAppRenderToken* token) { trace("render", token && token->lock); }
extern "C" void xp_app_sd_recovery() { trace("recovery"); }
XpAppEventResult xp_app_event(const XpAppEvent* event) {
  auto& v = event->value;
  if (event->kind == XP_APP_NAVIGATE) {
    auto& launch = v.navigate;
    auto& data = launch.value;
    switch (launch.kind) {
      case XP_APP_BOOT:
        trace("boot");
        break;
      case XP_APP_CRASH:
        trace("panic");
        break;
      case XP_APP_SETTINGS:
        trace("settings", data.settings_section);
        break;
      case XP_APP_FILE_TRANSFER:
        trace("network", data.transfer_join_network);
        break;
      case XP_APP_READER:
        trace("open", data.reader.fast_initial, data.reader.path.len,
              digest(data.reader.path.data, data.reader.path.len));
        break;
      case XP_APP_MESSAGE:
        trace("message", data.message->style, data.message->font,
              digest(data.message->text.data, data.message->text.len));
        break;
      default:
        trace("navigate", launch.kind);
    }
  } else if (event->kind == XP_APP_HOME_REQUESTED) {
    trace("home", v.home.menu, v.home.clean_initial);
  } else if (event->kind == XP_APP_BOOT_INPUT_STATE) {
    trace("boot.input", v.boot_input.allow_sleep_at, v.boot_input.suppress_power, v.boot_input.power_held);
  } else if (event->kind == XP_APP_RENDER_REQUESTED) {
    trace("request", v.render_immediate);
  } else {
    trace("event", event->kind);
  }
  if (scenario.reject == event->kind && (event->kind != XP_APP_NAVIGATE || v.navigate.kind != XP_APP_BOOT)) {
    trace("refused", event->kind);
    return XP_APP_EVENT_OUT_OF_MEMORY;
  }
  return XP_APP_ACCEPTED;
}

#if CROSSPOINT_VECTOR_FONTS
struct {
  bool enabled = false, recovered = false;
  bool usesUiVector() {
    trace("vector", enabled);
    return enabled;
  }
  bool recoverUiFont(GfxRenderer&) {
    trace("recover", recovered);
    return recovered;
  }
  void begin(GfxRenderer&) { trace("fonts.sd"); }
  void applyUiFont(GfxRenderer&, const char*) { trace("fonts.apply"); }
} sdFontSystem;
int makeUiTarget(GfxRenderer&) { return 1; }
void refreshSharedUiThemeTokens(int target) { trace("tokens", target); }
#endif

// clang-format off
#include "ActivityManager.h"
#include "RenderLock.h"
#include "ActivityManager.cpp"
// clang-format on
ActivityManager activityManager(renderer, mappedInputManager);

// Run the real task until it blocks again. Queue counts persist across waits.
void runRender() {
  Task previous = task;
  task = Render;
  try {
    trampoline(context);
    std::abort();
  } catch (Blocked&) {
    task = previous;
  }
}
void forbiddenWait(Task caller) {
  Task previous = task;
  task = caller;
  try {
    activityManager.requestUpdateAndWait();
    trace("unexpected.wait");
  } catch (Assertion&) {
    trace("guarded");
  }
  task = previous;
}
uint32_t ulTaskNotifyTake(int clear, int wait) {
  trace("wait", clear, wait, notifications[task]);
  if (!notifications[task]) {
    if (task == Render) throw Blocked{};
    if (scenario.secondWaiter) forbiddenWait(Other);
    runRender();
    if (!notifications[task]) {
      trace("deadlock");
      return 0;
    }
  }
  int count = notifications[task];
  notifications[task] -= clear ? count : 1;
  trace("consume", count);
  return count;
}
extern "C" void* lock_render() { return hooks->render_lock(); }
extern "C" void* try_render() { return hooks->render_try_lock(); }
extern "C" void unlock_render(void* lock) { hooks->render_unlock(lock); }
extern "C" uint8_t remote(uint8_t button) {
  trace("remote.input", button);
  return 1;
}
extern "C" void delay_ms(uint32_t ms) { trace("idle.delay", ms); }
extern "C" void yield_task() { trace("yield"); }
