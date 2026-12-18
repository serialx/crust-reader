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
bool available = true, denyCommands = false;
int finishes = 0;
std::deque<bleturner::port::RawEdge> edges;

namespace bleturner::port {
bool compiledIn() {
  std::cout << " status";
  return available;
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

#include "I18nKeys.h"
#include "physical_defaults.h"

extern "C" {
void* xp_test_ble_open();
void xp_test_ble_close(void*);
void xp_test_ble_resumed(void*);
void xp_test_ble_loop(void*, bool);
void xp_test_ble_activate(void*, int);
void xp_test_ble_select(void*, int);
void xp_test_ble_clear(void*, int);
void xp_test_ble_back(void*);
const XpUiSettingsRow* xp_test_ble_rows(void*, const char**);
}
static XpUiInput inputFrame{};
static void setupApp() {
  static auto legacy = appTestLegacy();
  static auto resources = appTestResources();
  static auto runtime = appTestRuntime();
  static auto epub = unexpectedEpubLeaves();
  static XpAppCompatibility compat{};
  resources.buffer_allocate = [](XpAppMemoryDomain, size_t n) {
    return denyCommands ? nullptr : static_cast<uint8_t*>(malloc(n));
  };
  resources.buffer_release = [](XpAppMemoryDomain, uint8_t* p) { free(p); };
  resources.translate = [](uint16_t id) -> XpAppText {
    const char* value = id == static_cast<uint16_t>(StrId::STR_CONNECTING) ? "STR_CONNECTING"
                        : id == static_cast<uint16_t>(StrId::STR_BT_HOLD)  ? "Hold"
                                                                           : "label";
    return {reinterpret_cast<const uint8_t*>(value), strlen(value)};
  };
  epub.log = [](uint8_t, XpAppText, XpAppText msg) {
    std::string s(reinterpret_cast<const char*>(msg.data), msg.len);
    if (s == "repaint") std::cout << " repaint\n";
    if (s == "finish") {
      ++finishes;
      std::cout << " finish";
    }
    if (s == "list") std::cout << " list:" << clockMs;
  };
  epub.input_snapshot = [](XpUiInput* i) {
    *i = inputFrame;
    i->now_ms = clockMs;
  };
  epub.input_services = []() -> const XpUiReaderInputServices* {
    static XpUiReaderInputServices s{};
    return &s;
  };
  static XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  assert(xp_app_init(&platform, &compat) == XP_APP_OK);
}

struct Child {
  void* owner = xp_test_ble_open();
  std::string status;
  const XpUiSettingsRow* rows;
  Child() {
    assert(owner);
    read();
  }
  ~Child() { xp_test_ble_close(owner); }
  void read() {
    const char* message;
    rows = xp_test_ble_rows(owner, &message);
    status = message;
  }
  bool blocked = false;
  void selectIndex(int index) { xp_test_ble_select(owner, index); }
  void activateIndex(int index) {
    xp_test_ble_activate(owner, index);
    read();
  }
  void onRowLongPress(int index) {
    xp_test_ble_clear(owner, index);
    read();
  }
  void onBackButton() {
    xp_test_ble_back(owner);
    read();
  }
  void loop() {
    xp_test_ble_loop(owner, blocked);
    read();
  }
  void release(XpUiButton button) {
    clockMs += 250;
    inputFrame.released = button;
    loop();
    inputFrame = {};
  }
};

static void pollAndTeardown() {
  clockMs = 60000;
  devices = 0;
  Child scan;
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

  Child pair;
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

int main(int argc, char**) {
  bleturner::begin(host, SETTINGS.ble);
  setupApp();
  if (argc == 2) {
    available = false;
    const auto caps = bleturner::status().compiledIn ? 32 : 0;
    assert(!caps);
    for (uint8_t i = 0; i < 8; ++i)
      assert(xp_ui_settings_extra(XP_UI_SETTINGS_SECTION_NETWORK, caps, i) != XP_UI_SETTINGS_ACTION_BLUETOOTH);
    available = true;
    SETTINGS.ble.enabled = true;
    denyCommands = true;
    void* failed = xp_test_ble_open();
    assert(failed && finishes == 1 && !up);
    xp_test_ble_resumed(failed);
    xp_test_ble_loop(failed, false);
    assert(!up);
    xp_test_ble_close(failed);
    denyCommands = false;
    Child resumed;
    assert(up);
    assert(bleturner::rust::xp_ble_before_screen(0, false));
    resumed.loop();
    assert(!up);
    xp_test_ble_resumed(resumed.owner);
    resumed.loop();
    assert(up);
    devices = 24;
    resumed.activateIndex(1);
    assert(resumed.rows[24].enabled && !strcmp(resumed.rows[24].label, "Remote"));
    resumed.onBackButton();
    assert(bleturner::rust::xp_ble_before_screen(0, false));
    SETTINGS.ble.enabled = false;
    xp_test_ble_resumed(resumed.owner);
    resumed.loop();
    assert(!up);
    return 0;
  }
  Child child;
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
  assert(!strcmp(child.rows[0].value, "3:0=02 Hold"));
  child.onRowLongPress(0);
  assert(table.count == 0);
  child.activateIndex(0);
  edge(true, clockMs);
  edge(false, clockMs + 100);
  tick(250);
  assert(table.count == 1 && !(table.bindings[0] & bleturner::kHoldBit));
  assert(!strcmp(child.rows[0].value, "3:0=02"));
  child.onRowLongPress(0);
  child.activateIndex(0);
  edge(true, clockMs);
  tick(250);
  // Only a missing release permits the timeout to save a tap.
  tick(14999);
  assert(table.count == 0);
  tick(250);
  assert(table.count == 1 && !(table.bindings[0] & bleturner::kHoldBit));
  assert(!strcmp(child.rows[0].value, "3:0=02"));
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
  Child resumed;
  assert(up);
  resumed.onBackButton();
  assert(bleturner::rust::xp_ble_before_screen(0, false) && !up);
  std::cout << '\n';
  pollAndTeardown();
}
