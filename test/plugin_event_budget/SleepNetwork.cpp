#include <I18nKeys.h>
#include <xp_sleep_network.h>

#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <vector>

#include "../support/WifiCredentialStore.h"
#include "../ui_runtime/popup_app.h"

namespace {
uint32_t ticks;
std::string file, written;
int loads, writes, refreshes;
bool rowsLocked, fileLocked;
void record(const char* action, int arg = 0) { printf("%u %s %d\n", ticks, action, arg); }
}  // namespace

// Keep the shipping store and record its lock, read and migration write order.
extern "C" const XpWifiStorage XP_WIFI_STORAGE{
    .lock =
        [](bool disk, bool acquire) {
          bool& held = disk ? fileLocked : rowsLocked;
          assert(held != acquire);
          held = acquire;
          record(disk ? "file" : "rows", acquire);
        },
    .init = [](void*) { written.clear(); },
    .destroy = [](void*) {},
    .exists = [] { return true; },
    .read =
        [](void*) {
          assert(fileLocked);
          ++loads;
          record("read");
          return wifi_store::bytes(file);
        },
    .mkdir = [] { record("mkdir"); },
    .append =
        [](void*, const uint8_t* p, size_t n) {
          written.append(reinterpret_cast<const char*>(p), n);
          return true;
        },
    .write =
        [](void*) {
          assert(fileLocked && !rowsLocked);
          ++writes;
          record("write");
          puts(written.c_str());
          return true;
        },
    .key = []() -> const uint8_t* { abort(); },
    .encode = [](uint8_t*, size_t, size_t*, const uint8_t*, size_t) -> int { abort(); },
    .decode = [](uint8_t*, size_t, size_t*, const uint8_t*, size_t) -> int { abort(); },
    .log = [](uint32_t, size_t, size_t) {},
};

namespace {
uint32_t millis() {
  record("millis");
  return ticks;
}
void delay(uint32_t ms) {
  assert(ms == 100);
  record("delay", ms);
  ticks += ms;
}
#ifdef QUIET
#define LOG_INF(...)
#else
#define LOG_INF(tag, ...) logMessage(__VA_ARGS__)
void logMessage(const char* text) {
  assert(!strstr(text, "fixture"));
  record(text);
}
void logMessage(const char* format, auto... args) {
  char buf[200];
  snprintf(buf, sizeof(buf), format, args...);
  assert(!strstr(buf, "fixture"));
  record(buf);
}
#endif
struct {
  int level = 20;
  bool readBatteryPercentage(uint16_t& value) const {
    record("battery", level);
    if (level < 0) return false;
    value = level;
    return true;
  }
} powerManager;
enum { WL_CONNECTED = 1, WIFI_STA, WIFI_ALL_CHANNEL_SCAN, WIFI_CONNECT_AP_BY_SIGNAL };
constexpr int STR_LOADING_POPUP = static_cast<int>(StrId::STR_LOADING_POPUP);
int renderer;
int tr(int id) {
  assert(id == STR_LOADING_POPUP);
  record("translate", id);
  return id;
}
struct {
  void drawPopup(int, int id) {
    assert(id == STR_LOADING_POPUP && !fileLocked && !rowsLocked);
    record("popup", id);
    ++refreshes;
  }
} GUI;
struct {
  bool connected = false;
  int successAt = 0;
  int found = 5;
  int scans = 0;
  std::vector<std::string> attempts;
  void mode(int mode) {
    assert(mode == WIFI_STA);
    record("mode", mode);
  }
  void setScanMethod(int method) {
    assert(method == WIFI_ALL_CHANNEL_SCAN);
    record("scan-method", method);
  }
  void setSortMethod(int method) {
    assert(method == WIFI_CONNECT_AP_BY_SIGNAL);
    record("sort-method", method);
  }
  void persistent(bool enable) {
    assert(!enable);
    record("persistent");
  }
  void setSleep(bool enable) {
    assert(!enable);
    record("sleep");
  }
  void disconnect(bool off, bool erase) {
    assert(off && erase);
    record("disconnect");
  }
  void begin(const char* name, const char* pass) {
    assert(!rowsLocked && !fileLocked && pass && !*pass);
    record(name);
    attempts.emplace_back(name);
    if (int(attempts.size()) == successAt) connected = true;
  }
  int status() const {
    record("status", connected);
    return connected ? WL_CONNECTED : 0;
  }
  int16_t scanNetworks() {
    record("scan", found);
    return found;
  }
  std::string SSID(int i) const {
    const char* names[] = {"fixtureB", "unknown", "fixtureC", "fixtureB", "fixtureA"};
    record("ssid", i);
    return names[i];
  }
  int32_t RSSI(int i) const {
    const int signal[] = {-70, -1, -60, -50, -90};
    assert(i != 1);
    record("rssi", i);
    return signal[i];
  }
  void scanDelete() {
    record("delete");
    ++scans;
  }
} WiFi;
namespace trustedtime {
void startSync() { record("time"); }
}  // namespace trustedtime
struct ScreenshotInfo {
  enum class ReaderType { None } readerType;
  int progressPercent, endProgressPercent;
};
struct {
  void prepareForSleep() {}
  ScreenshotInfo getScreenshotInfo() { return {}; }
} activityManager;
struct {
  std::string openEpubPath;
} APP_STATE;
namespace pluginevents {
struct DrainLimits {
  int count, ms;
};
struct Var {
  const char *key, *value;
};
enum class Event { SleepEnter };
void emit(Event, const Var*, size_t) {}
bool wants;
bool wantsConnectAny() { return wants; }
void drain(int*, int count, DrainLimits limits) {
  assert(count == 4 && limits.count == 4 && limits.ms == 15000);
  record("drain");
}
}  // namespace pluginevents
#define CONFIG_IDF_TARGET_ESP32C3 1
struct RenderLock {
  static inline bool held;
  RenderLock() {
    assert(!held);
    held = true;
  }
  ~RenderLock() { held = false; }
};
namespace syncEngine {
bool pending;
int prepared, sent;
bool sleepSyncPending() { return pending; }
void cancelSleepSync() {
  record("cancel");
  pending = false;
}
bool prepareSleepSync() {
  assert(RenderLock::held);
  ++prepared;
  record("prepare");
  return true;
}
void syncOnSleep() {
  assert(RenderLock::held);
  ++sent;
  record("sync");
  pending = false;
}
}  // namespace syncEngine
#include "join.inc"

#ifdef RUST_SLEEP
extern "C" void run_sleep(uint8_t (*)(), bool (*)(bool, uintptr_t*, uint8_t));
extern "C" bool wants_connect() { return pluginevents::wants; }
extern "C" void before_sleep() { record("drain"); }
extern "C" void prepare_sleep_sync() {
  RenderLock lock;
  syncEngine::prepareSleepSync();
}
void deliverSleepPluginEvents(SleepNetwork& network) {
  static SleepNetwork* current;
  current = &network;
  run_sleep([]() -> uint8_t { return WiFi.status() == WL_CONNECTED; },
            [](bool, uintptr_t*, uint8_t phase) {
              if (phase == 1) return current->join(true);
#ifdef SPLIT_SYNC
              if (phase == 3) {
                record("sleep-page");
                return joinForSleepSync(*current);
              }
#ifdef UPLOAD_PHASE
              if (phase == 5 && syncEngine::pending) {
                RenderLock lock;
                syncEngine::syncOnSleep();
                return true;
              }
#else
              if (phase == 4) uploadOnSleep();
#endif
#endif
              return false;
            });
  current = nullptr;
}
#endif

void run(bool plugin, int rows, int success, int level = 20, bool allowed = true, int found = 5) {
  ticks = UINT32_MAX - 500;
  const auto start = ticks;
  WiFi = {};
  WiFi.found = found;
  WiFi.successAt = success;
  WiFi.connected = success < 0;
  powerManager.level = level;
  syncEngine::pending = true;
  pluginevents::wants = plugin;
  loads = writes = refreshes = syncEngine::prepared = syncEngine::sent = 0;
  file = R"({"lastConnectedSsid":"fixtureA","credentials":[)";
  for (int i = 0; i < rows; ++i) {
    if (i) file += ',';
    file += std::string(R"({"ssid":"fixture)") + char('A' + i) + R"("})";
  }
  file += "]}";
  SleepNetwork network(allowed);
  deliverSleepPluginEvents(network);
#ifdef SPLIT_SYNC
  assert(!joinForSleepSync(network));
#else
  record("sleep-page");
  syncBookOnSleep(network);
  syncBookOnSleep(network);
#endif
  const bool load = allowed && success >= 0 && (level < 0 || level >= 20);
  assert(loads == load && refreshes == (load && plugin) && writes == (load && rows > 0));
  assert(!fileLocked && !rowsLocked && !RenderLock::held && !syncEngine::pending);
  assert(syncEngine::prepared == (allowed && success != 0) && syncEngine::sent == syncEngine::prepared);
  assert(WiFi.scans == (load && rows > 1));
  std::vector<std::string> expected;
  if (load && (rows == 1 || (rows > 1 && found > 0))) {
    expected.push_back(rows == 1 || found == 5 ? "fixtureA" : "fixtureB");
    if (rows > 1 && success != 1) expected.push_back(found == 5 ? "fixtureB" : "fixtureC");
  }
  assert(WiFi.attempts == expected);
  assert(ticks - start == expected.size() * 10100 - (success > 0 ? 10000 : 0));
}
}  // namespace

int main() {
  static const auto legacy = appTestLegacy();
  static auto resources = appTestResources();
  static const auto runtime = appTestRuntime();
  static const auto epub = unexpectedEpubLeaves();
  static XpAppCompatibility compatibility{};
  static constexpr uint8_t loading[] = "Loading";
  resources.translate = [](uint16_t id) -> XpAppText {
    assert(id == STR_LOADING_POPUP);
#ifndef FROZEN_POPUP
    tr(id);
#endif
    return {loading, sizeof(loading) - 1};
  };
  resources.popup_draw = [](XpAppText text) -> XpUiRect {
    assert(text.data == loading && text.len == sizeof(loading) - 1);
#ifdef FROZEN_POPUP
#include "frozen.inc"
    popup();
#else
    GUI.drawPopup(renderer, STR_LOADING_POPUP);
#endif
    return {};
  };
  const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  for (bool plugin : {true, false}) {
    run(plugin, 3, 0);
    run(plugin, 3, 2);
    run(plugin, 3, 2, 20, true, 4);
    run(plugin, 3, 0, 20, true, -1);
    run(plugin, 1, 1, -1);
    run(plugin, 1, 0);
    run(plugin, 0, 0);
    run(plugin, 3, 0, 19);
    run(plugin, 3, -1, 19);
    run(plugin, 3, -1, 20, false);
    run(plugin, 3, 0, 20, false);
  }
}
