#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdio>
#include <optional>
#include <string>
#include <vector>

namespace {
uint32_t ticks;
uint32_t millis() { return ticks; }
void delay(uint32_t ms) { ticks += ms; }
std::string logs;
#define LOG_INF(tag, ...) logMessage(__VA_ARGS__)
void logMessage(const char* text) { logs += text; }
void logMessage(const char* format, auto... args) {
  char buf[200];
  snprintf(buf, sizeof(buf), format, args...);
  logs += buf;
}
struct WifiCredential {
  std::string ssid;
  std::string password;
};
struct {
  int count = 3;
  int loads = 0;
  void loadFromFile() { ++loads; }
  int getCredentialCount() const { return count; }
  std::string getLastConnectedSsid() const { return "fixtureA"; }
  std::optional<WifiCredential> getCredentialAt(int) const {
    if (!count) return {};
    return WifiCredential{"fixtureA", {}};
  }
  std::optional<WifiCredential> findCredential(const std::string& name) const {
    if (name == "unknown") return {};
    return WifiCredential{name, {}};
  }
} WIFI_STORE;
void xp_wifi_store_load() { WIFI_STORE.loadFromFile(); }
int xp_wifi_store_count() { return WIFI_STORE.getCredentialCount(); }
namespace wifi_store {
auto getCredentialAt(int index) { return WIFI_STORE.getCredentialAt(index); }
auto getLastConnectedSsid() { return WIFI_STORE.getLastConnectedSsid(); }
auto findCredential(const std::string& key) { return WIFI_STORE.findCredential(key); }
}  // namespace wifi_store
struct {
  int level = 20;
  bool readBatteryPercentage(uint16_t& value) const {
    if (level < 0) return false;
    value = level;
    return true;
  }
} powerManager;
enum { WL_CONNECTED = 1, WIFI_STA, WIFI_ALL_CHANNEL_SCAN, WIFI_CONNECT_AP_BY_SIGNAL, STR_LOADING_POPUP };
int renderer;
int tr(int id) { return id; }
struct {
  void drawPopup(int, int) {}
} GUI;
struct {
  int connected = 0;
  int successAt = 0;
  int scans = 0;
  std::vector<std::string> attempts;
  void mode(int) {}
  void setScanMethod(int) {}
  void setSortMethod(int) {}
  void persistent(bool) {}
  void setSleep(bool) {}
  void disconnect(bool, bool) {}
  void begin(const char* name, const char*) {
    attempts.emplace_back(name);
    if (int(attempts.size()) == successAt) connected = WL_CONNECTED;
  }
  int status() const { return connected; }
  int scanNetworks() { return 5; }
  std::string SSID(int i) const {
    const char* names[] = {"fixtureB", "unknown", "fixtureC", "fixtureB", "fixtureA"};
    return names[i];
  }
  int RSSI(int i) const {
    const int signal[] = {-70, -1, -60, -50, -90};
    return signal[i];
  }
  void scanDelete() { ++scans; }
} WiFi;
namespace trustedtime {
void startSync() {}
}  // namespace trustedtime
#include "join.inc"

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
void cancelSleepSync() { pending = false; }
bool prepareSleepSync() {
  assert(RenderLock::held);
  ++prepared;
  return true;
}
void syncOnSleep() {
  assert(RenderLock::held);
  ++sent;
  pending = false;
}
}  // namespace syncEngine
#include "sync.inc"
}  // namespace

int main() {
  ticks = UINT32_MAX - 500;
  const auto start = ticks;
  SleepNetwork failed(true);
  assert(!failed.join(true));
  syncEngine::pending = true;
  syncBookOnSleep(failed);
  assert(!syncEngine::pending && !syncEngine::prepared && !syncEngine::sent);
  assert(WiFi.scans == 1 && WIFI_STORE.loads == 1 && ticks - start == 20200);
  assert((WiFi.attempts == std::vector<std::string>{"fixtureA", "fixtureB"}));
  assert(logs.find("fixture") == std::string::npos);
  WiFi = {};
  powerManager.level = 19;
  SleepNetwork low(true);
  assert(!low.join(false) && !low.join(true) && WIFI_STORE.loads == 1 && WiFi.attempts.empty());
  WiFi.connected = WL_CONNECTED;
  assert(SleepNetwork(true).join(false) && !SleepNetwork(false).join(true));
  WiFi = {};
  powerManager.level = -1;
  WIFI_STORE.count = 1;
  WiFi.successAt = 1;
  SleepNetwork shared(true);
  assert(shared.join(true));
  syncEngine::pending = true;
  syncBookOnSleep(shared);
  syncBookOnSleep(shared);
  assert(!RenderLock::held && syncEngine::prepared == 1 && syncEngine::sent == 1);
  assert(WiFi.scans == 0 && WiFi.attempts.size() == 1);
  assert(logs.find("fixture") == std::string::npos);
}
