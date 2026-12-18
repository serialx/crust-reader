#include <cassert>
#include <deque>
#include <iostream>
#include <vector>

#include "BleRust.h"
#include "xp_settings.h"
#include "xp_ui_settings.h"

uint32_t clockMs = 0;
uint32_t millis() { return clockMs; }
const char* address = "01:02:03:04:05:06";
bool up = false, scanningNow = false, linkedNow = false, reject = false, failure = false;
bool connectingNow = false;
uint8_t devices = 0, bonds = 0;
std::deque<bleturner::port::RawEdge> edges;

namespace bleturner::port {
bool compiledIn() {
  std::cout << " status";
  return true;
}
bool begin() {
  std::cout << " begin";
  up = true;
  return up;
}
bool end(uint32_t timeout) {
  std::cout << " end:" << timeout;
  up = linkedNow = scanningNow = connectingNow = false;
  return true;
}
bool running() { return up; }
bool stopping() { return false; }
bool connected() { return linkedNow; }
bool connecting() { return connectingNow; }
ConnectionActivity connectionActivity() { return {}; }
bool scanning() { return scanningNow; }
void poll() { std::cout << " poll:" << clockMs; }
bool popRaw(RawEdge& out) {
  std::cout << " raw";
  if (edges.empty()) return false;
  out = edges.front();
  edges.pop_front();
  return true;
}
bool popKey(KeyPress&) {
  std::cout << " key";
  return false;
}
bool armBondedReconnect(uint8_t, const char*) { std::abort(); }
Peer linked() {
  std::cout << " linked";
  return linkedNow ? Peer{address, "Remote"} : Peer{"", ""};
}
void scan(uint32_t duration) {
  std::cout << " scan:" << duration;
  scanningNow = duration != 0;
}
bool connect(const char* addr) {
  std::cout << " connect:" << addr;
  failure = reject;
  connectingNow = !reject;
  return !reject;
}
void disconnect() { std::abort(); }
void forget(const char* addr) {
  std::cout << " forget:" << addr;
  bonds = 0;
  linkedNow = false;
}
bool takeConnectFailure(char* out, size_t size) {
  std::cout << " failure:" << size;
  if (!failure) return false;
  strcpy(out, "Failed");
  failure = false;
  return true;
}
uint8_t bondCount() {
  std::cout << " bonds";
  return bonds;
}
Peer bond(uint8_t i) {
  std::cout << " bond:" << unsigned(i);
  return {address, ""};
}
uint8_t foundCount() {
  std::cout << " foundCount";
  return devices;
}
Peer found(uint8_t i) {
  std::cout << " found:" << unsigned(i);
  return {address, "Remote"};
}
bool spawnStart() { std::abort(); }
uint32_t nowMs() { return millis(); }
void sleepMs(uint32_t) { std::abort(); }
Memo& restartMemo() {
  static Memo memo{};
  return memo;
}
}  // namespace bleturner::port

static const bleturner::Host host{[] { return bleturner::Heap{300000, 200000}; },
                                  [] { return true; },
                                  [](bleturner::Action) { return false; },
                                  [] { return true; },
                                  [] { return false; },
                                  [] {},
                                  [](bool hold) { std::cout << " hold:" << hold; },
                                  [](bool, const char*, va_list) {},
                                  nullptr};

struct {
  bleturner::Config ble;
  void saveToFile() {
    std::cout << " save:" << unsigned(ble.enabled) << ":" << ble.peerAddr << ":" << ble.peerName << ":"
              << unsigned(ble.remoteCount) << ":" << unsigned(ble.remotes[0].count) << ":"
              << ble.remotes[0].bindings[0];
  }
} SETTINGS;

// Reject the write after recording the config. The settings store oracle checks serialized bytes.
extern "C" const XpSettingsStorage XP_SETTINGS_STORAGE = {
    [](void*, XpStoreSink* sink, XpStorePersistOps* file) {
      SETTINGS.saveToFile();
      *sink = {nullptr, [](void*, const uint8_t*, size_t) { return true; }};
      *file = {nullptr, [](void*, uint32_t) { return false; }};
    },
    [](XpSettingsValue*, size_t, XpStoreSettings*, const uint8_t**, const void**) { return SIZE_MAX; },
    [](void*, bool ok) { assert(!ok); }};

struct GfxRenderer {};
struct MappedInputManager {
  enum class Button { Confirm };
  bool wasLongPressed(Button, int) { return false; }
};
struct {
  uint32_t visit() const { return 1; }
} activityManager;
struct SettingsUiRow;
struct SettingsUiActivity {
  MappedInputManager mappedInput;
  XpUiListState state{};
  XpUiInput input{};
  bool blocked = false;
  SettingsUiActivity(const char*, GfxRenderer&, MappedInputManager&, int) { resetSelection(); }
  struct RenderLock {
    explicit RenderLock(SettingsUiActivity&) {}
  };
  bool hasUiStorage() const { return true; }
  void requestUpdate() { std::cout << " repaint\n"; }
  bool consumeRejectedInput() { return blocked; }
  bool rustSceneRejected() { return false; }
  int selectedIndex() const { return state.selected; }
  void selectIndex(int i) { xp_ui_settings_list_select(&state, i, listCount()); }
  void resetSelection() { xp_ui_settings_list_init(&state, 0); }
  void finish() { std::cout << " finish"; }
  virtual void onEnter() {}
  virtual void loop() {
    if (!input.released) return;
    std::cout << " list:" << clockMs;
    const auto effect = xp_ui_settings_list_update(&state, &input, listCount());
    if (effect.kind == XP_UI_CANCEL)
      onBackButton();
    else {
      assert(effect.kind == XP_UI_ACTIVATE);
      activateIndex(effect.value);
    }
  }
  void release(XpUiButton button) {
    clockMs += 250;
    input.now_ms = clockMs;
    input.released = button;
    loop();
    input = {};
  }
  virtual void prepareRows() {}
  virtual int listCount() const = 0;
  virtual const SettingsUiRow* rowAt(int) const = 0;
  virtual void activateIndex(int) = 0;
  virtual const char* headerTitle() const = 0;
  virtual void onBackButton() = 0;
  virtual void onRowLongPress(int) = 0;
};
#include "I18nKeys.h"
struct {
  const char* get(StrId) const { return ""; }
} I18N;
#define tr(id) #id
#include "child.inc"

static void pollAndTeardown(GfxRenderer& renderer, MappedInputManager& input) {
  clockMs = 60000;
  devices = 0;
  BleSettingsActivity scan(renderer, input);
  scan.onEnter();
  scan.selectIndex(1);
  scan.release(XP_UI_CONFIRM);
  assert(scanningNow && !scan.rows[1].enabled);
  // A rejected input frame still services the radio.
  scan.blocked = true;
  scan.release(XP_UI_BACK);
  assert(scanningNow);
  scan.blocked = false;
  scan.release(XP_UI_BACK);
  assert(!scanningNow && up);
  scan.selectIndex(1);
  scan.release(XP_UI_CONFIRM);
  assert(scanningNow);
  // A screen replacement can bypass Back and stop an active scan directly.
  assert(bleturner::rust::xp_ble_before_screen(0, false) && !scanningNow && !up);
  std::cout << '\n';

  BleSettingsActivity pair(renderer, input);
  pair.onEnter();
  pair.selectIndex(1);
  pair.release(XP_UI_CONFIRM);
  devices = 1;
  clockMs += 250;
  pair.loop();
  assert(pair.rows[1].enabled);
  // The five-second repaint threshold is sampled only on a due poll.
  devices = 0;
  clockMs += 4999;
  pair.loop();
  assert(pair.rows[1].enabled);
  clockMs += 1;
  pair.loop();
  assert(pair.rows[1].enabled);
  clockMs += 249;
  pair.loop();
  assert(!pair.rows[1].enabled);
  devices = 1;
  clockMs += 5000;
  pair.loop();
  assert(pair.rows[1].enabled);
  pair.selectIndex(1);
  pair.release(XP_UI_CONFIRM);
  assert(!scanningNow && connectingNow && pair.status == "STR_CONNECTING");
  // Finish is requested before the final poll. Only the transition stops the radio.
  pair.release(XP_UI_BACK);
  assert(connectingNow && up);
  assert(bleturner::rust::xp_ble_before_screen(0, false) && !connectingNow && !up);
  assert(SETTINGS.ble.enabled && !SETTINGS.ble.peerAddr[0] && !SETTINGS.ble.peerName[0]);
  std::cout << '\n';
}

int main() {
  bleturner::begin(host, SETTINGS.ble);
  GfxRenderer renderer;
  MappedInputManager input;
  BleSettingsActivity child(renderer, input);
  child.onEnter();
  child.activateIndex(0);
  child.activateIndex(1);
  auto tick = [&](uint32_t ms) {
    clockMs += ms;
    child.loop();
  };
  // Idle scan, stop and restart. The first poll is due at 250 ms.
  tick(249);
  tick(1);
  scanningNow = false;
  tick(14750);
  child.activateIndex(0);
  devices = 1;
  tick(5000);
  // A refusal consumes the failure once and leaves the saved choice alone.
  reject = true;
  child.activateIndex(1);
  tick(250);
  assert(!SETTINGS.ble.peerAddr[0] && child.status == "Failed");
  reject = false;
  child.activateIndex(1);
  child.activateIndex(1);
  assert(!SETTINGS.ble.peerAddr[0]);
  connectingNow = false;
  linkedNow = true;
  bonds = 1;
  tick(5000);
  assert(!strcmp(SETTINGS.ble.peerName, "Remote"));
  child.activateIndex(3);
  auto edge = [](bool down, uint32_t at) { edges.push_back({3, 0, 2, down, 0, 0, false, at}); };
  // Real release timestamps distinguish a hold from a tap even on a late poll.
  auto& table = SETTINGS.ble.remotes[0];
  child.activateIndex(0);
  edge(true, clockMs);
  tick(250);
  tick(2100);
  assert(!SETTINGS.ble.remoteCount);
  edge(false, clockMs);
  tick(900);
  assert(table.bindings[0] & bleturner::kHoldBit);
  child.onRowLongPress(0);
  assert(table.count == 0);
  child.activateIndex(0);
  edge(true, clockMs);
  edge(false, clockMs + 100);
  tick(250);
  assert(table.count == 1 && !(table.bindings[0] & bleturner::kHoldBit));
  child.onRowLongPress(0);
  child.activateIndex(0);
  edge(true, clockMs);
  tick(250);
  // Only a missing release permits the timeout to save a tap.
  tick(14999);
  assert(table.count == 0);
  tick(250);
  assert(table.count == 1 && !(table.bindings[0] & bleturner::kHoldBit));
  child.activateIndex(1);
  tick(15000);
  assert(child.rows[0].enabled && table.count == 1);
  child.activateIndex(1);
  linkedNow = false;
  tick(250);
  child.onBackButton();
  child.activateIndex(2);
  child.activateIndex(0);
  assert(!SETTINGS.ble.peerAddr[0] && !SETTINGS.ble.remoteCount);
  child.onBackButton();
  child.activateIndex(1);
  child.onBackButton();
  child.activateIndex(0);
  assert(!up);
  child.activateIndex(0);
  child.onBackButton();
  child.loop();
  assert(bleturner::rust::xp_ble_before_screen(0, false) && !up);
  std::cout << '\n';
  // Re-entry with the saved opt-in must start the radio again.
  BleSettingsActivity resumed(renderer, input);
  resumed.onEnter();
  assert(up);
  resumed.onBackButton();
  assert(bleturner::rust::xp_ble_before_screen(0, false) && !up);
  std::cout << '\n';
  pollAndTeardown(renderer, input);
}
