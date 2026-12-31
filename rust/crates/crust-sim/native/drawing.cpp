// One translation unit owns the firmware globals and packed font descriptors.
// setup() and loop() are not the host entry points.
#include <BleRust.h>
#include <MemoryManager.h>
#include <mach-o/getsect.h>
#include <mach-o/ldsyms.h>
#include <xp_sync_exchange.h>

#include "activities/RenderLock.h"
#include "activities/RustAppResources.h"
#include "activities/reader/RustEpubResources.h"
#include "boot.h"

// Reader entry can be the first use of the function-local shaping mutex.
// Construct it before main.cpp's font registry so it survives registry teardown.
extern "C" void xp_native_shape_lock(bool);
namespace {
struct ShapingLifetime {
  ShapingLifetime() {
    xp_native_shape_lock(true);
    xp_native_shape_lock(false);
  }
} shapingLifetime;
}  // namespace

#include "main.cpp"

// Only immutable, linked image bytes may be borrowed as flash.
bool esp_ptr_in_drom(const void* p) {
  for (auto section : {"__const", "__cstring"}) {
    unsigned long size = 0;
    auto data = getsectiondata(&_mh_execute_header, "__TEXT", section, &size);
    if (data && uintptr_t(p) - uintptr_t(data) < size) return true;
  }
  return false;
}

// Use the same byte offsets checked by SettingsBoard.cpp. The host kit and
// the Rust settings adapter must see each edit before the next paint.
#pragma clang diagnostic push
#pragma clang diagnostic ignored "-Winvalid-offsetof"
#define CHECK_LAYOUT(field, offset, width)                                                                 \
  static_assert(offsetof(CrossPointSettings, field) - offsetof(CrossPointSettings, vibration) == offset && \
                sizeof(SETTINGS.field) == width);
XP_SETTINGS_FIELDS(CHECK_LAYOUT)
#undef CHECK_LAYOUT
static_assert(offsetof(CrossPointSettings, vibration) % 4 == 1);
static_assert(offsetof(CrossPointSettings, keyboardLayouts) % alignof(uint16_t) == 0);
static_assert(offsetof(CrossPointSettings, ble) % alignof(uint32_t) == 0);
#pragma clang diagnostic pop
uint8_t* settings = &SETTINGS.vibration;

void tiltContext(XpHalTiltContext*);
static XpAppRuntime* runtimeTable;
static XpAppResources* appTable;
static XpEpubLeaves* epubTable;
ActivityManager::ActivityManager(GfxRenderer& r, MappedInputManager& i) : renderer(r), mappedInput(i) {}
ActivityManager::~ActivityManager() = default;
void ActivityManager::renderTaskLoop() { unserved("renderTaskLoop"); }
void ActivityManager::begin(const XpAppRuntime&) {
  XpAppPlatform platform{appTable, runtimeTable, epubTable};
  call("xp_app_init");
  check(xp_app_init(&platform, &compatibility) == XP_APP_OK, "app init");
}
freeink::EpdBus::~EpdBus() = default;
InputManager::InputManager() = default;
HalGPIO gpio;
HalPowerManager powerManager;
HalFrontlight HalFrontlight::instance;
HalTiltSensor halTiltSensor;
void HalGPIO::begin() { _deviceType = DeviceType::X3; }
bool HalGPIO::isXteinkDevice() const {
  return BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX3 ||
         BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX3Uc8279 ||
         BoardConfig::ACTIVE.board == BoardConfig::Board::XteinkX4;
}
bool HalGPIO::hasEdgeSideButtons() const { return _deviceType == DeviceType::X3; }
bool HalGPIO::hasTouch() const { return board[XP_SETTINGS_TOUCH]; }
bool HalGPIO::isUsbConnected() const { return sample.usb; }
HalGPIO::WakeupReason HalGPIO::getWakeupReason() const {
  call("display.dispatch");
  return static_cast<WakeupReason>(wakeReason());
}
bool HalGPIO::isPressed(uint8_t key) const { return heldButtons() & (1u << key); }
bool HalGPIO::wasPressed(uint8_t key) const { return pressedButtons() & (1u << key); }
bool HalGPIO::wasReleased(uint8_t key) const { return releasedButtons() & (1u << key); }
void HalGPIO::setSharedConfirmPowerShortPressEmitsPower(bool on) {
  if (on) unserved("shared confirm");
}
XpHalInputPoll HalGPIO::pollRaw() {
  pollButtons();
  return {&state, heldButtons(), sample.usb};
}
XpHalClock* xp_exchange_clock(XpHalClockServices* services) { return halClock.readContext(*services); }
uint32_t xp_exchange_age() { return halClock.readAgeMs(); }
bool Rtc::begin() { return board[XP_SETTINGS_CLOCK]; }
void HalTiltSensor::begin() { state.available = board[XP_SETTINGS_TILT]; }
uint32_t millis() { return sample.loopTick; }
// Reader entry and exit log the configured contiguous DRAM budget. This
// ceiling does not account for live allocations. Check CSS admission against chip logs.
uint32_t HostEsp::getFreeHeap() const {
  const char* text = std::getenv("CRUST_SIM_HEAP_BYTES");
  if (!text || !*text) unserved("reader heap budget");
  char* end;
  const auto budget = std::strtoul(text, &end, 10);
  check(!*end && budget <= UINT32_MAX, "reader heap budget");
  return budget;
}
uint32_t HostEsp::getMaxAllocHeap() const { return getFreeHeap(); }
// Same fixed internal DRAM snapshot as the page and cache decisions.
extern "C" size_t heap_caps_get_largest_free_block(unsigned) { return ESP.getMaxAllocHeap(); }
extern "C" size_t heap_caps_get_free_size(unsigned) { return ESP.getFreeHeap(); }

void gpio_hold_en(int) { unserved("gpio_hold_en"); }
void gpio_hold_dis(int) { unserved("gpio_hold_dis"); }
void digitalWrite(int, int) { unserved("digitalWrite"); }
void pinMode(int, int) { unserved("pinMode"); }

static bool locked;
XpHalPowerServices HalPowerManager::services() {
  return {this,
          [](void*, XpHalPowerOp op, int32_t argument) -> int32_t {
            call("power.operation");
            switch (op) {
              case XP_HAL_POWER_FREQUENCY:
                std::printf("frequency %d\n", argument);
                return 1;
              case XP_HAL_POWER_WIFI:
                return sample.wifi;
              case XP_HAL_POWER_LOCK:
                check(!locked, "power lock");
                locked = true;
                return 0;
              case XP_HAL_POWER_UNLOCK:
                check(locked, "power unlock");
                locked = false;
                return 0;
              default:
                unserved("power.operation");
            }
          },
          [](void*, uint32_t event, uint32_t arg, uint32_t, uint32_t, uint32_t) {
            std::printf("power %u %u\n", event, arg);
          },
          LOW_POWER_FREQ};
}
void HalPowerManager::begin() { state.normal_freq = sample.frequency; }
static const PresentationSource* splash;
static std::string replayPath;
void invalidateFonts() {
  ++fontTableGeneration;
  std::puts("source stale");
}
extern "C" void xp_native_menu_forget(const XpUiCommand*, size_t);
static void replayRows(void* context, PresentationRows& rows) {
  auto* file = static_cast<FILE*>(context);
  check(file, "withdrawn source replayed");
  uint8_t strip[99 * 80];
  for (int first = 0; first < 528; first += 80) {
    const int count = std::min(80, 528 - first);
    check(rows.paintRows(strip, first, count), "replay rows");
    check(std::fwrite(strip, 99, count, file) == size_t(count), "replay file");
  }
}
static void verifyHome() {
  checkDetached();
  check(epubTable->display_source(nullptr), "null detach");
  checkDetached();
  const auto* shown = renderer.displayedSource();
  if (sourceTest != SourceTest::Replay) {
    check(shown == splash, "failed Home published");
    std::puts("Home unpublished");
    return;
  }
  check(shown && shown != splash, "Home published");
  auto* file = std::fopen(replayPath.c_str(), "wb");
  check(file && shown->withPresentationRows(replayRows, file), "replay");
  check(!std::fclose(file), "close replay");
  // Home still owns its slot. Withdraw while the render lock pins it.
  xp_native_menu_forget(reinterpret_cast<const XpUiCommand*>(shown), 1);
  check(!renderer.displayedSource() && !shown->withPresentationRows(replayRows, nullptr), "withdraw");
  std::puts("Home withdrawn");
}
// Optional second pass. The observation borrows the displayed source
// before the render guard is released, without withdrawing it or painting again.
static void observeDisplay() {
  const auto* shown = renderer.displayedSource();
  const auto number = panelRefreshes();
  if (!shown) {
    std::printf("no source %u\n", number);
    return;
  }
  auto path = replayPath + "." + std::to_string(number);
  auto* file = std::fopen(path.c_str(), "wb");
  check(file, "open displayed image");
  bool ok = shown->withPresentationRows(replayRows, file);
  check(!std::fclose(file), "close displayed image");
  std::printf("observed %u %d %d\n", number, int(ok), int(display.isInverted()));
}
// The probe runs input and render on one thread. A native theme change
// may only enter between frames. Catch blocking re-entry in either direction.
static bool nativeLocked, painting;
bool RenderLock::heldByCaller() { return peek(); }
bool RenderLock::peek() { return nativeLocked || painting; }
RenderLock::RenderLock(Mode mode) {
  if (mode != Mode::Blocking) unserved("RenderLock::Try");
  check(!nativeLocked && !painting, "recursive theme lock");
  call("theme.lock");
  isLocked = nativeLocked = true;
}
RenderLock::~RenderLock() {
  check(nativeLocked && isLocked, "theme unlock");
  call("theme.unlock");
  nativeLocked = false;
}
static void changeRenderPower(bool take, bool locked) {
  check(nativeLocked == locked && painting != take, "render scope");
  painting = take;
  static bool valid;
  auto ctx = powerManager.context();
  if (take) {
    call("xp_hal_power_lock");
    valid = xp_hal_power_lock(ctx.state, &ctx.services);
    display.setInverted(SETTINGS.screenInverted != 0);
  } else {
    call("xp_hal_power_unlock");
    xp_hal_power_unlock(ctx.state, &ctx.services, valid);
    std::puts("render complete");
    if (!endTick)
      verifyHome();
    else if (std::getenv("CRUST_SIM_REPLAY"))
      observeDisplay();
  }
}
void renderPower(bool take) { changeRenderPower(take, false); }
// The picker waits for the progress picture before validating the file.
// Complete that synchronous request on this thread under the native lock.
void ActivityManager::requestUpdateAndWait() {
  RenderLock lock;
  XpAppRenderToken token{&lock};
  changeRenderPower(true, true);
  call("xp_app_render");
  xp_app_render(&token);
  changeRenderPower(false, true);
}
uint16_t HalPowerManager::getBatteryPercentage() const {
  XpHalBatteryServices services{nullptr,
                                []() {
                                  call("battery.millis");
                                  return millis();
                                },
                                [](void*, uint16_t* p) {
                                  call("battery.read");
                                  *p = sample.charge;
                                  return true;
                                },
                                [](void*) -> uint16_t { unserved("battery.adc"); }};
  call("xp_hal_power_battery");
  return xp_hal_power_battery(&batteryState, &services, BoardConfig::ACTIVE.batteryGauge.gaugeAddr != 0);
}
extern "C" uint8_t xp_ble_atomic_load8(const uint8_t* p, int order) {
  call(__func__);
  return __atomic_load_n(p, order);
}
extern "C" void xp_ble_atomic_store8(uint8_t* p, uint8_t x, int order) {
  call(__func__);
  __atomic_store_n(p, x, order);
}

static const XpAppResources& app() { return rustAppResources(renderer, mappedInputManager); }
static const XpEpubLeaves& leaves() { return rustEpubResources(renderer, mappedInputManager); }
// A damaged page may never draw the chapter list. Check the safe rectangle
// at the ABI crossing even when it has no effect on the error picture.
#undef xp_reader_rect
extern "C" XpUiRect kit_xp_reader_rect(bool);
extern "C" XpUiRect xp_reader_rect(bool header) {
  if (header) unserved("reader header rectangle");
  call(__func__);
  const auto rect = kit_xp_reader_rect(header);
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  check(rect.x == safe.x && rect.y == safe.y && rect.w == safe.width && rect.h == safe.height, "XTC safe rectangle");
  return rect;
}

// Setup and Reader saves share the shipping CrossPointState owner.
bool showBootScreen() { return APP_STATE.showBootScreen; }
#undef xp_strings_assign
extern "C" void kit_xp_strings_assign(std::string*, size_t, XpStoreBytes);
extern "C" void xp_strings_assign(std::string* text, size_t i, XpStoreBytes b) {
  call(__func__);
  if (i || text != &APP_STATE.openEpubPath) unserved("xp_strings_assign");
  kit_xp_strings_assign(text, i, b);
}

void selectLanguage() { I18N.setLanguage(static_cast<Language>(settings[Field::language])); }
void reloadTheme() { UITheme::getInstance().reload(); }

// Compare the return PC with the two function ranges of this linked probe.
__attribute__((noinline)) static uint32_t chordClock() {
  call("runtime.now_ms");
  static uint32_t previous;
  auto value = sample.loopTick;
  if (!sample.captured && (contactsAt(value) & powerMask)) {
    check(sample.consumed < sample.clock.size(), "missing clock call");
    const auto& entry = sample.clock[sample.consumed++];
    const auto pc =
        reinterpret_cast<uintptr_t>(__builtin_return_address(0)) - reinterpret_cast<uintptr_t>(&_mh_execute_header);
    check(pc >= entry.begin && pc < entry.end, "wrong clock caller or order");
    value = entry.ms;
    std::printf("clock call %zu %u\n", sample.consumed, value);
  }
  check(value >= previous, "backward clock");
  previous = value;
  return value;
}

void startDrawing(XpAppResources& resources, XpAppRuntime& runtime, XpEpubLeaves& epub) {
  gpio.begin();
  BoardConfig::ACTIVE = BoardConfig::XTEINK_X3;
  halClock.begin();
  halTiltSensor.begin();
  powerManager.begin();
  appTable = &resources;
  runtimeTable = &runtime;
  epubTable = &epub;
  resources.font_owner = app().font_owner;
#define BIND(table, owner, name)  \
  table.name = [](auto... args) { \
    call(#table "." #name);       \
    return owner().name(args...); \
  }
  BIND(resources, app, language);
  BIND(resources, app, settings_snapshot);
  BIND(resources, app, popup_facts);
  BIND(resources, app, theme_snapshot);
  BIND(resources, app, refresh);
  BIND(resources, app, buffer_allocate);
  BIND(resources, app, buffer_release);
  BIND(resources, app, path_exists);
  BIND(epub, leaves, heap_snapshot);
  BIND(epub, leaves, fonts_ensure_loaded);
  BIND(epub, leaves, framebuffer_lend);
  BIND(epub, leaves, framebuffer_restore);
  BIND(epub, leaves, protection_index);
  BIND(epub, leaves, file_size);
  BIND(epub, leaves, file_open_read);
  BIND(epub, leaves, file_open_write);
  BIND(epub, leaves, file_close);
  BIND(epub, leaves, path_mkdir);
  BIND(epub, leaves, path_remove_tree);
  BIND(epub, leaves, log_enabled);
  BIND(epub, leaves, log);
  BIND(epub, leaves, display_source);
  epub.render_physical_query = [](uint8_t query) {
    call("epub.render_physical_query");
    const auto value = leaves().render_physical_query(query);
    if (query == XP_EPUB_RENDER_FREE_HEAP || query == XP_EPUB_RENDER_MAX_BLOCK)
      std::printf("reader %s %u\n", query == XP_EPUB_RENDER_FREE_HEAP ? "free" : "block", value);
    return value;
  };
  BIND(epub, leaves, input_snapshot);
  BIND(epub, leaves, input_screen_point);
  BIND(epub, leaves, popup_open);
  BIND(epub, leaves, popup_active);
  BIND(epub, leaves, popup_input);
  BIND(epub, leaves, popup_show);
  BIND(epub, leaves, popup_close);
  BIND(epub, leaves, status_facts);
  BIND(epub, leaves, text_storage);
  BIND(epub, leaves, child_list_theme);
  BIND(epub, leaves, render_orientation);
  BIND(epub, leaves, child_wait_paint);
  BIND(epub, leaves, file_seek);
  BIND(epub, leaves, file_read);
  BIND(epub, leaves, file_write);
  BIND(epub, leaves, path_remove);
  BIND(epub, leaves, path_rename);
  BIND(epub, leaves, render_margins);
  BIND(epub, leaves, render_geometry);
  BIND(epub, leaves, cache_lock);
  BIND(epub, leaves, cache_unlock);
  BIND(epub, leaves, hyphen_language);
  BIND(epub, leaves, build_allocator);
  BIND(epub, leaves, file_position);
  epub.render_physical_operation = [](const XpEpubPhysicalOp* op) {
    call("epub.render_physical_operation");
    if (op->kind == XP_EPUB_RENDER_CLEANUP && op->value == 1) std::puts("screenshot cleanup");
    return leaves().render_physical_operation(op);
  };
  BIND(epub, leaves, file_flush);
  BIND(epub, leaves, storage_write_file_atomic);
  BIND(epub, leaves, render_busy);
  BIND(epub, leaves, input_sources);
  BIND(epub, leaves, input_facts);
  BIND(epub, leaves, has_sync_credentials);
  BIND(epub, leaves, wifi_connected);
  BIND(resources, app, screenshot_file);
  BIND(resources, app, screenshot_write);
  BIND(resources, app, screenshot_paint);
  if (sample.clock.empty()) {
    BIND(runtime, appRuntime, now_ms);
    runtime.screenshot_source = [](const char*, bool, void*, XpScreenshotCapture) {
      unserved("runtime.screenshot_source");
    };
    runtime.delay_ms = [](uint32_t) { unserved("runtime.delay_ms"); };
  } else {
    runtime.now_ms = chordClock;
    runtime.screenshot_source = [](const char* path, bool bands, void* context, XpScreenshotCapture capture) {
      call("runtime.screenshot_source");
      const auto* shown = renderer.displayedSource();
      check(bands && shown && !sample.captured, "missing or repeated screenshot source");
      check(sample.consumed == sample.clock.size(), "unused clock calls");
      sample.captured = true;
      std::printf("screenshot begin %s\n", path);
      appRuntime().screenshot_source(path, bands, context, capture);
      check(renderer.displayedSource() == shown, "screenshot source not republished");
      std::puts("screenshot published");
      if (std::getenv("CRUST_SIM_REPLAY")) observeDisplay();
    };
    runtime.delay_ms = [](uint32_t ms) {
      call("runtime.delay_ms");
      check(sample.captured && sample.elapsedMs == 0, "unexpected screenshot delay");
      const auto before = sample.loopTick;
      sample.elapsedMs += ms;
      sample.loopTick += ms;
      std::printf("screenshot delay %u %u\n", before, sample.loopTick);
    };
  }
  BIND(runtime, appRuntime, input_poll);
  BIND(runtime, appRuntime, sleep_enter);
  BIND(runtime, appRuntime, input_mapped_query);
  BIND(runtime, appRuntime, input_power_suppressed);
  BIND(runtime, appRuntime, loop_settings);
  BIND(runtime, appRuntime, display_geometry);
  BIND(runtime, appRuntime, header_back_clear);
  BIND(runtime, appRuntime, display_poll);
  BIND(runtime, appRuntime, diagnostic);
  BIND(runtime, appRuntime, frontlight_present);
  BIND(runtime, appRuntime, light_state);
#undef BIND
  runtime.raw_input_sample = [](XpHalRawInput* out) {
    call("runtime.raw_input_sample");
    // The idle check queries only contact on either ladder (xp_hal_input_adc).
    const auto buttons = contactsAt(sample.loopTick);
    *out = {uint8_t((buttons >> 6) & 1), 0, (buttons & 15) ? 0 : 4095, (buttons & 48) ? 0 : 4095};
  };
  runtime.memory_diagnostic = [] {
    call("runtime.memory_diagnostic");
    std::puts("host memory report");
  };
  runtime.tilt_context = tiltContext;
  runtime.power_context = [](XpHalPowerContext* out) {
    call("runtime.power_context");
    *out = powerManager.context();
  };
  runtime.wifi_active = []() -> uint8_t {
    call("runtime.wifi_active");
    return sample.wifi;
  };
  runtime.console_service = [](uint8_t pending) -> uint8_t {
    call("runtime.console_service");
    if (pending || sample.console) unserved("console");
    return 0;
  };
  runtime.render_lock = []() -> void* {
    call("runtime.render_lock");
    check(!nativeLocked && !painting, "recursive render lock");
    nativeLocked = true;
    return &nativeLocked;
  };
  runtime.render_unlock = [](void* token) {
    call("runtime.render_unlock");
    check(token == &nativeLocked && nativeLocked && !painting, "reader unlock");
    nativeLocked = false;
  };
  runtime.render_try_lock = []() -> void* {
    call("runtime.render_try_lock");
    if (nativeLocked || painting) return nullptr;
    nativeLocked = true;
    return &nativeLocked;
  };
  // The utility dialog still calls the native model callbacks directly.
  static bool dialogLocked;
  runtime.model_lock = [] {
    call("runtime.model_lock");
    check(!dialogLocked, "recursive dialog lock");
    dialogLocked = true;
  };
  runtime.model_unlock = [] {
    call("runtime.model_unlock");
    check(dialogLocked, "dialog unlock");
    dialogLocked = false;
  };
  runtime.battery_capacity_step = []() -> uint8_t {
    call("runtime.battery_capacity_step");
    return sample.capacity;
  };
  setupDisplayAndFonts(false);
}
void startHome(const char* events) {
  replayPath = std::string(events) + ".replay";
  splash = renderer.displayedSource();
  check(renderer.displayedSource(), "splash published");
  XpAppEvent event{.kind = XP_APP_HOME_REQUESTED};
  event.value.home = {static_cast<uint8_t>(HomeMenuItem::NONE), false};
  call("xp_app_event");
  xp_app_event(&event);
  const bool held = mappedInputManager.isPowerHeld();
  mappedInputManager.setPowerSuppressed(held);
  event = {.kind = XP_APP_BOOT_INPUT_STATE};
  event.value.boot_input = {sample.allowSleepAt, 1, static_cast<uint8_t>(held)};
  call("xp_app_event");
  xp_app_event(&event);
}
freeink::MemoryManager& freeink::MemoryManager::instance() {
  static MemoryManager manager;
  return manager;
}
void freeink::MemoryManager::registerSink(Sink sink) {
  static std::vector<Sink> sinks;
  sinks.push_back(std::move(sink));
}
bool HalGPIO::wasSwipe(float&, float&, float&, float&) const { return false; }
bool HalGPIO::wasHomeKeyPressed() const { return false; }
bool HalGPIO::wasHomeKeyTapped() const { return false; }
bool HalGPIO::wasHomeKeyLongPressed() const { return false; }
bool HalGPIO::hasHomeKey() const { return false; }
bool HalGPIO::wasAnyPressed() const { return pressedButtons(); }
bool HalGPIO::wasAnyReleased() const { return releasedButtons(); }
bool HalGPIO::wasTouchActivity() const { return false; }
bool HalGPIO::hasToggleSwitch() const { return false; }
bool HalGPIO::isToggleSwitchOn() const { return false; }
bool HalGPIO::wasUsbStateChanged() const { return state.usb_changed; }
unsigned long HalGPIO::getPowerButtonHeldTime() const { return sample.loopTick - sample.powerStart; }
bool HalGPIO::wasTouchTap(float&, float&) const { return false; }
bool HalGPIO::isTouchTapCandidate(float&, float&, unsigned long&) const { return false; }
bool HalGPIO::wasTouchLongPress(float&, float&) const { return false; }
bool HalGPIO::isTouchHeldAt(float&, float&) const { return false; }
bool HalGPIO::wasTouchReleased() const { return false; }
unsigned long HalGPIO::lastTouchHeldMs() const { return 0; }
unsigned long HalGPIO::getHeldTime() const { return buttonDuration(); }
bool InputManager::isPowerButtonPhysicallyPressed() const { return heldButtons() & (1u << HalGPIO::BTN_POWER); }

uint64_t cardCapacity();
bool cardUsage(uint64_t&);
uint64_t HalStorage::sdTotalBytes() { return cardCapacity(); }
bool HalStorage::sdUsedBytes(uint64_t& used) { return cardUsage(used); }
extern "C" int64_t sampledEpoch();
bool Rtc::now(DateTime& out) {
  const time_t now = sampledEpoch();
  struct tm t;
  if (!gmtime_r(&now, &t)) return false;
  out = {uint16_t(t.tm_year + 1900), uint8_t(t.tm_mon + 1), uint8_t(t.tm_mday), uint8_t(t.tm_hour),
         uint8_t(t.tm_min),          uint8_t(t.tm_sec),     uint8_t(t.tm_wday)};
  return true;
}

bool bleturner::beforeSleep(uint32_t timeout) { return rust::xp_ble_stop_now(timeout); }
bool ActivityManager::isReaderActivity() const { return facts().reader_in_stack != 0; }
void ActivityManager::goToSleep(bool fromTimeout) {
  XpAppEvent event{.kind = XP_APP_SLEEP_REQUESTED};
  event.value.sleep_from_timeout = fromTimeout;
  check(xp_app_event(&event) == XP_APP_ACCEPTED, "sleep event");
}
HalPowerManager::Lock::Lock() {
  const auto s = powerManager.services();
  valid = xp_hal_power_lock(&powerManager.state, &s);
}

HalPowerManager::Lock::~Lock() {
  const auto s = powerManager.services();
  xp_hal_power_unlock(&powerManager.state, &s, valid);
}
WifiObj WiFi;
int WifiObj::status() {
  if (sample.wifi) unserved("connected WiFi");
  return 0;
}
int WifiObj::getMode() { return sample.wifi ? WIFI_STA : WIFI_MODE_NULL; }
bool HalTiltSensor::deepSleep() {
  XpHalTiltContext ctx;
  tiltContext(&ctx);
  return xp_hal_tilt_sleep(ctx.state, &ctx.services);
}
void HalStorage::prepareForDeepSleep() { call("card.sleep"); }
void drainLogs() { std::fflush(stdout); }
bool sleeping;
void HalPowerManager::startDeepSleep(HalGPIO&, bool hold) const {
  check(!hold && !sleeping && state.locked && !locked, "shutdown");
  sleeping = true;
  call("power.sleep");
}
