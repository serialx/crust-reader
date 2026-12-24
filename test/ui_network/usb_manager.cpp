#include <xp_ffi.h>
#include <xp_ui_network.h>

#include <atomic>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <future>
#include <mutex>
#include <string>
#include <string_view>

#include "../reader_lifecycle/physical_defaults.h"
#include "app_leaves.h"

struct MappedInputManager {
  enum class Button { Power };
  bool wasPressed(Button) const { return pressed & XP_UI_POWER; }
  void setPowerSuppressed(bool value) { powerSuppressed = value; }
  uint32_t pressed = 0;
  bool home = false, lightPanel = false, powerSuppressed = false;
} input;
auto& mappedInputManager = input;
enum class UsbDriveState : uint8_t { Unsupported, WaitingForHost, Connected, Ejected, Disconnected, IoError };
struct {
  int begin = 0, end = 0, disconnect = 0, beginWithPendingNavigation = 0;
  bool suspended = false, startOk = true;
  UsbDriveState phase = UsbDriveState::WaitingForHost;
} Storage;
uint32_t testNow = 0;
int restarts = 0, prepared = 0, popups = 0, releases = 0, restores = 0;
bool sleeping = false;
bool buildOkay = true, acceptScene = true;
unsigned headers = 0;
std::atomic<bool> refreshing = false, finishRefresh = true;
std::mutex model, panel;
XpUiUsbState expected{};
extern "C" {
bool xp_usb_begin() {
  assert(releases == 1 && !restores && !refreshing);
  if (xp_app_test_pending_kind()) ++Storage.beginWithPendingNavigation;
  ++Storage.begin;
  return Storage.startOk;
}
void xp_usb_end() { ++Storage.end; }
uint8_t xp_usb_state() { return static_cast<uint8_t>(Storage.phase); }
bool xp_usb_suspended() { return Storage.suspended; }
bool xp_usb_disconnect() { return ++Storage.disconnect; }
bool prepareStorageHandoffRestart() {
  assert(Storage.end == 1 && !popups);
  ++prepared;
  return !sleeping;
}
void finishStorageHandoffRestart() {
  assert(prepared == 1 && popups == 1);
  ++restarts;
}
// RESTART_LEAF
void xp_usb_release_fonts() { ++releases; }
void xp_usb_restore_fonts() {
  assert(!Storage.begin || (!Storage.startOk && Storage.end));
  ++restores;
}
void xp_usb_layout(XpUiNetworkLayout* out) {
  *out = {{0, 0, 528, 792}, {4, 8, 520, 776}, 1, 12, 36, 40, 16, 6, 0};
  if (!buildOkay) out->screen.w = 0;
}
int16_t xp_usb_height(void*, uint32_t, int32_t, int16_t, uint8_t bold, uint8_t) { return bold ? 24 : 18; }
void xp_usb_draw(void*, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) { std::abort(); }
uint8_t xp_app_test_drain();
void xp_test_fail_allocation_after(size_t);
size_t xp_test_allocation_attempts();
}
bool send(XpAppEvent event) { return xp_app_event(&event) == XP_APP_ACCEPTED; }
void paint() {
  std::lock_guard lock(panel);
  XpAppRenderToken token{&panel};
  xp_app_render(&token);
}
uint8_t checkScene(const XpUiScene* scene, const XpUiPaint* resources) {
  if (xp_app_test_is_home()) return 1;
  XpUiNetworkLayout layout{};
  xp_usb_layout(&layout);
  XpUiNetworkTextServices text{nullptr, xp_usb_height};
  XpUiCommand commands[6]{};
  XpUiBuffer buffer{commands, nullptr, 6, 0};
  XpUiScene reference{};
  assert(xp_ui_network_usb_view(&expected, &layout, &text, &buffer, &reference));
  assert(scene->refresh == XP_UI_FAST && scene->command_count == reference.command_count);
  assert(!memcmp(scene->commands, commands, scene->command_count * sizeof(*commands)));
  for (unsigned i = 1; i < scene->command_count; ++i)
    assert(resources->resource_valid(nullptr, commands[i].resource, commands[i].generation));
  if (acceptScene) {
    assert(commands[1].resource == XP_UI_NETWORK_HEADER);
    const auto before = headers;
    resources->resource(resources->context, nullptr, scene->commands + 1, layout.screen);
    assert(headers == before + 1);
  }
  return acceptScene;
}
class ActivityManager {
 public:
  XpAppLegacy legacy = appTestLegacy();
  XpAppResources resources = appTestResources();
  XpAppRuntime runtime = appTestRuntime();
  XpAppCompatibility compatibility{};
  enum class PendingAction { None, Push, Pop, Replace, ReplaceForSleep };
  void begin() {
    legacy.create = [](const XpAppLaunch*) -> void* { std::abort(); };
    runtime.input_mapped_snapshot = [](uint8_t, uint8_t full, uint8_t, XpAppMappedSnapshot* snapshot) {
      *snapshot = {};
      snapshot->home_gesture = input.home;
      snapshot->light_panel_gesture = input.lightPanel;
      snapshot->input.pressed = input.pressed & (full ? UINT32_MAX : XP_UI_POWER);
      snapshot->input.now_ms = testNow;
    };
    runtime.now_ms = [] { return testNow; };
    runtime.delay_ms = [](uint32_t n) {
      if (n == 10 || n == 50) return;  // Driver pacing.
      assert(n == 20);
      assert(Storage.end == 1);
      testNow += n;
    };
    runtime.ble_before_screen_change = [](uint8_t) -> uint8_t { return 1; };
    runtime.render_lock = []() -> void* {
      panel.lock();
      return &panel;
    };
    runtime.render_unlock = [](void*) { panel.unlock(); };
    runtime.model_lock = [] { model.lock(); };
    runtime.model_unlock = [] { model.unlock(); };
    runtime.frontlight_present = []() -> uint8_t { return 1; };
    resources.paint_scene = checkScene;
    resources.translate = [](uint16_t id) -> XpAppText {
      const auto* label = xp_i18n_get(0, id);
      return {reinterpret_cast<const uint8_t*>(label), strlen(label)};
    };
    resources.header_draw = [](XpUiRect r, XpAppText title, XpAppText subtitle, uint8_t kind) {
      assert(r.x == 0 && r.y == 12 && r.w == 528 && r.h == 36);
      assert(kind == 1 && !subtitle.data);
      assert(std::string_view(reinterpret_cast<const char*>(title.data), title.len) == "USB Drive");
      ++headers;
    };
    resources.popup_draw = [](XpAppText text) -> XpUiRect {
      assert(prepared == 1 && !restarts);
      assert(std::string_view(reinterpret_cast<const char*>(text.data), text.len) == "Loading");
      ++popups;
      return {};
    };
    resources.refresh = [](uint8_t kind) {
      assert(kind == XP_UI_FAST);
      refreshing = true;
      while (!finishRefresh) std::this_thread::yield();
      refreshing = false;
    };
    static auto epub = unexpectedEpubLeaves();
    epub.child_wait_paint = paint;
    epub.log = [](uint8_t, XpAppText, XpAppText) {};
    const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
    assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  }
  XpAppFacts facts() const { return compatibility.activity_facts(); }
  std::string currentName() const {
    assert(!xp_app_test_current_legacy());
    return xp_app_test_is_home() ? "Home" : "UsbDrive";
  }
  PendingAction pendingAction() const { return static_cast<PendingAction>(xp_app_test_pending_kind()); }
  void loop();
  void popActivity();
  bool requiresExclusiveStorageLoop() const;
};
// PRODUCTION_METHODS

int main(int argc, char** argv) {
  assert(argc == 3);
  const bool buildFailure = std::string(argv[1]) == "build";
  const std::string action = argv[2];
  ActivityManager activityManager;
  activityManager.begin();
  buildOkay = !buildFailure;
  acceptScene = buildFailure;
  expected.preparing = 1;
  XpAppEvent launch{.kind = XP_APP_NAVIGATE};
  launch.value.navigate.kind = XP_APP_USB_DRIVE;
  if (action == "oom" || action == "unsupported") {
    if (action == "oom") xp_test_fail_allocation_after(0);
    assert(xp_app_event(&launch) == XP_APP_REJECTED);
    if (action == "oom") assert(xp_test_allocation_attempts() == 1);
    assert(!Storage.begin && !Storage.end && !releases && !restores && !restarts);
    return 0;
  }
  if (action == "accepted") {
    buildOkay = acceptScene = true;
    assert(send(launch));
    assert(Storage.begin == 1 && activityManager.requiresExclusiveStorageLoop());
    activityManager.loop();
    assert(Storage.begin == 1 && !Storage.end && !restarts);
    return 0;
  }
  assert(send(launch));
  assert(releases == 1 && !restores && activityManager.requiresExclusiveStorageLoop());
  assert(Storage.begin == 0 && Storage.end == 0 && restarts == 0);
  if (action == "delayed" || action == "stale") {
    activityManager.loop();
    buildOkay = acceptScene = true;
    finishRefresh = false;
    auto render = std::async(std::launch::async, paint);
    while (!refreshing) std::this_thread::yield();
    input.home = action == "stale";
    activityManager.loop();
    assert(!Storage.begin);
    finishRefresh = true;
    render.get();
    input.home = false;
    activityManager.loop();
    if (action == "stale")
      assert(!Storage.begin && restores == 1);
    else
      assert(Storage.begin == 1);
  } else if (action.starts_with("active")) {
    // A successful later preparing frame permits Begin exactly once.
    activityManager.loop();
    buildOkay = acceptScene = true;
    Storage.startOk = action != "active-failed";
    paint();
    activityManager.loop();
    expected.preparing = 0;
    expected.phase = Storage.startOk ? XP_UI_USB_WAITING : XP_UI_USB_IO_ERROR;
    expected.start_failed = !Storage.startOk;
    paint();
    if (action == "active-geometry") {
      for (auto phase : {UsbDriveState::Connected, UsbDriveState::WaitingForHost, UsbDriveState::IoError}) {
        Storage.phase = phase;
        activityManager.loop();
        expected.phase = static_cast<uint8_t>(phase);
        paint();
      }
      return 0;
    }
    buildOkay = !buildFailure;
    acceptScene = buildFailure;
    paint();
    assert(Storage.begin == 1 && activityManager.requiresExclusiveStorageLoop());
    activityManager.popActivity();
    for (int n = 0; n < 3; ++n) activityManager.loop();
    assert(activityManager.currentName() == "UsbDrive");
    assert(activityManager.pendingAction() == ActivityManager::PendingAction::Pop);
    assert(Storage.begin == 1 && Storage.end == 0 && restarts == 0);
    if (action == "active-wait" || action == "active-failed") {
      testNow += Storage.startOk ? 299999 : 29999;
      activityManager.loop();
      assert(!Storage.end && !restarts);
      ++testNow;
    } else if (action == "active-eject") {
      Storage.phase = UsbDriveState::Ejected;
    } else if (action == "active-io") {
      Storage.phase = UsbDriveState::IoError;
      activityManager.loop();
      assert(Storage.disconnect == 1 && Storage.end == 0 && restarts == 0);
      assert(activityManager.requiresExclusiveStorageLoop());
      testNow += 1000;
    } else if (action == "active-suspend") {
      Storage.phase = UsbDriveState::Connected;
      Storage.suspended = true;
      activityManager.loop();
      assert(Storage.end == 0 && restarts == 0 && activityManager.requiresExclusiveStorageLoop());
      testNow += 2000;
    } else if (action == "active-back") {
      input.pressed = XP_UI_BACK;
    } else if (action == "active-power") {
      input.pressed = XP_UI_POWER;
    } else if (action == "active-home") {
      input.home = true;
    } else {
      Storage.phase = UsbDriveState::Disconnected;
    }
    sleeping = action == "active-sleep";
    activityManager.loop();
    assert(Storage.end == 1 && prepared == 1);
    assert(restarts == !sleeping && popups == !sleeping);
    assert(input.powerSuppressed == (action == "active-power"));
    // Restart is terminal on hardware; a returning host restart must still not navigate.
    assert(activityManager.currentName() == "UsbDrive");
    assert(activityManager.pendingAction() == ActivityManager::PendingAction::Pop);
    assert(activityManager.requiresExclusiveStorageLoop());
    input.pressed = 0;
    input.home = false;
    activityManager.loop();
    assert(Storage.end == 1 && prepared == 1 && restarts == !sleeping);
    assert(activityManager.currentName() == "UsbDrive");
    assert(!restores);
    assert(xp_app_test_drain());
    assert(restores == !Storage.startOk);
    assert(Storage.end == 1);
  } else if (action.starts_with("panel-")) {
    activityManager.loop();  // Consume Rejected and request the retry frame.
    buildOkay = acceptScene = true;
    const bool before = action == "panel-before";
    if (before) paint();
    input.lightPanel = true;
    activityManager.loop();
    input.lightPanel = false;  // One input frame, like the top-edge swipe.
    if (!before) paint();
    activityManager.loop();
    assert(activityManager.currentName() == "UsbDrive");
    assert(xp_app_test_parent_count() == 0);
    assert(activityManager.pendingAction() == ActivityManager::PendingAction::None);
    assert(Storage.begin == 1 && Storage.beginWithPendingNavigation == 0);
    assert(Storage.end == 0 && restarts == 0 && activityManager.requiresExclusiveStorageLoop());
  } else {
    const bool recovered = action.find('-') != std::string::npos;
    const bool before = action.ends_with("-before");
    if (recovered) {
      activityManager.loop();  // Consume Rejected before delivering cancellation.
      buildOkay = acceptScene = true;
      if (before) paint();
    }
    if (action.starts_with("back")) input.pressed = XP_UI_BACK;
    if (action.starts_with("power")) input.pressed = XP_UI_POWER;
    if (action.starts_with("home")) input.home = true;
    activityManager.loop();
    input.pressed = 0;
    input.home = false;
    if (recovered && !before) paint();
    for (int n = 0; n < 2; ++n) activityManager.loop();
    assert(activityManager.currentName() == "Home" && restores == 1);
    assert(activityManager.pendingAction() == ActivityManager::PendingAction::None);
    assert(!activityManager.requiresExclusiveStorageLoop());
    assert(Storage.begin == 0 && Storage.end == 0 && restarts == 0);
    buildOkay = acceptScene = true;
    input.pressed = 0;
    input.home = false;
    paint();
    activityManager.loop();
    assert(Storage.begin == 0 && Storage.end == 0 && restarts == 0);
  }
  std::printf("%s/%s passed\n", argv[1], argv[2]);
}
