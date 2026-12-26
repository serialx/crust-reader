#include "Runtime.h"

#include <cstdarg>

#include "BleRust.h"

namespace bleturner {
namespace {
Heap noHeap() { return {0, 0}; }
#ifdef XP_APP_TEST
bool noRelease() { return true; }
bool noDeliver(Action) { return false; }
#endif
bool noYield() { return true; }
bool noTransfer() { return false; }
#ifdef XP_APP_TEST
void noRestart() {}
#endif
void noHold(bool) {}
void noLog(bool, const char*, va_list) {}
// Guarded entries are host-oracle debt; shipping calls the Rust owner directly.
constexpr Host kNoHost{noHeap,
#ifdef XP_APP_TEST
                       noRelease, noDeliver,
#endif
                       noYield,   noTransfer,
#ifdef XP_APP_TEST
                       noRestart,
#endif
                       noHold,    noLog,      nullptr};
Config noConfig;
const Host* host = &kNoHost;

#ifdef BLE_PAGE_TURNER_PROBE
constexpr bool kProbe = true;
#else
constexpr bool kProbe = false;
#endif

void heapMap() {
  static uint8_t mapsLeft = 2;
  if (mapsLeft > 0 && host->heapMap != nullptr) {
    --mapsLeft;
    host->heapMap("ble-skipped");
  }
}

// Guarded entries are host-oracle debt; shipping calls the Rust owner directly.
const rust::Services services{[] { return host->heap(); },
#ifdef XP_APP_TEST
                              [] { return host->releaseCaches(); },
                              [](uint8_t action) { return host->deliver(static_cast<Action>(action)); },
#endif
                              [] { return host->yieldForRadio(); },
                              [] { return host->fileTransferActive(); },
#ifdef XP_APP_TEST
                              [] { host->restartIntoBook(); },
#endif
                              [](bool hold) { host->holdFullSpeed(hold); },
                              kProbe,
                              heapMap,
                              port::compiledIn,
                              port::begin,
                              port::end,
                              port::running,
                              port::stopping,
                              port::connected,
                              port::connecting,
                              port::connectionActivity,
                              port::scanning,
                              port::poll,
                              [](port::RawEdge* out) { return port::popRaw(*out); },
                              [](port::KeyPress* out) { return port::popKey(*out); },
                              port::armBondedReconnect,
                              port::linked,
                              port::scan,
                              port::connect,
                              port::disconnect,
                              port::forget,
                              port::spawnStart,
                              port::nowMs,
                              port::sleepMs,
                              [] { return &port::restartMemo().magic; },
                              defaultTableFor,
                              &activeProfile(),
                              port::bondCount,
                              port::bond,
                              port::foundCount,
                              port::found,
                              port::takeConnectFailure};
struct Initialize {
  Initialize() { rust::xp_ble_init(&services, &noConfig); }
} initialize;
}  // namespace

extern "C" void xp_ble_log(const bool error, const char* format, ...) {
  va_list args;
  va_start(args, format);
  host->log(error, format, args);
  va_end(args);
}

namespace detail {
void startTask() { rust::xp_ble_start_task(); }
bool startAsync() { return rust::xp_ble_start_async(); }
bool suspend(uint32_t timeout) { return rust::xp_ble_suspend(timeout); }
bool stopForIdle() { return rust::xp_ble_stop_idle(); }
bool heapRestartWanted() { return rust::xp_ble_restart_wanted(); }
#ifdef BLETURNER_TESTING
void resetForTests() {
  host = &kNoHost;
  noConfig = Config{};
  rust::xp_ble_init(&services, &noConfig);
  rust::xp_ble_reset();
}
#endif
}  // namespace detail

void begin(const Host& h, Config& c) {
  host = &h;
  rust::xp_ble_init(&services, &c);
}
void requestConnect() { rust::xp_ble_request_connect(); }
bool stopNow(uint32_t timeout) { return rust::xp_ble_stop_now(timeout); }
bool beforeSleep(uint32_t timeout) { return rust::xp_ble_stop_now(timeout); }
void settleStart() { rust::xp_ble_settle_start(); }
BuildRelease beforeChapterBuild() { return static_cast<BuildRelease>(rust::xp_ble_before_build()); }
void afterPaint() { rust::xp_ble_after_paint(); }
bool holdsHeap() { return rust::xp_ble_holds_heap(); }
Status status() {
  Status result{};
  rust::xp_ble_status(&result);
  return result;
}
Why why() { return static_cast<Why>(rust::xp_ble_why()); }
LinkNote linkNote() { return static_cast<LinkNote>(rust::xp_ble_note()); }
void acknowledgeLinkNote() { rust::xp_ble_acknowledge(); }
bool switchOn() { return rust::xp_ble_switch_on(); }
bool switchOff() { return rust::xp_ble_switch_off(); }
bool service() { return rust::xp_ble_service(); }
void scan(uint32_t duration) { port::scan(duration); }
bool pair(const char* addr, const char* name) { return rust::xp_ble_pair(addr, name); }
void disconnect() { port::disconnect(); }
bool forget(const char* addr) { return rust::xp_ble_forget(addr); }
uint8_t bondCount() { return port::bondCount(); }
Peer bond(uint8_t index) { return port::bond(index); }
uint8_t foundCount() { return port::foundCount(); }
Peer found(uint8_t index) { return port::found(index); }
Peer linked() { return port::linked(); }
bool takeConnectFailure(char* out, size_t len) { return port::takeConnectFailure(out, len); }
bool pollEvent(Event& event) { return rust::xp_ble_poll_event(&event); }
#ifdef BLE_PAGE_TURNER_PROBE
void injectFrame(const uint8_t* frame, size_t len) {
  rust::xp_ble_probe_table();
  if (len > 0) port::inject(frame, len);
}
unsigned rawOverflows() { return port::rawOverflows(); }
#endif
#ifdef BLE_PAGE_TURNER_STACK_PROBE
uint32_t startStackLeft() { return port::startStackLeft(); }
#endif
}  // namespace bleturner

// Platform synchronization leaf for Rust targets without native atomics (ESP32-C3).
extern "C" {
uint8_t xp_ble_atomic_load8(const uint8_t* value, int order) { return __atomic_load_n(value, order); }
void xp_ble_atomic_store8(uint8_t* value, uint8_t desired, int order) { __atomic_store_n(value, desired, order); }
uint8_t xp_ble_atomic_swap8(uint8_t* value, uint8_t desired, int order) {
  return __atomic_exchange_n(value, desired, order);
}
bool xp_ble_atomic_cas8(uint8_t* value, uint8_t* expected, uint8_t desired, int success, int failure) {
  return __atomic_compare_exchange_n(value, expected, desired, false, success, failure);
}
}
