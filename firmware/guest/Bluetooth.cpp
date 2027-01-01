// The shared Runtime.cpp owns the application's service table and atomics.
// Return copies of the radio task's snapshots. Only the guest loop borrows
// the two strings, and copies them before the next peer lookup.
#include <xp_app.h>

#include "RadioPort.h"
#include "SilentRestart.h"

// The shared restart owner checks sleep and captures the live frontlight
// when it arms the reader destination. A refusal must precede the popup.
extern "C" uint8_t board_ble_restart(uint8_t phase, uint8_t) {
  switch (static_cast<XpAppBleRestartPhase>(phase)) {
    case XP_APP_BLE_RESTART_ALLOWED:
      return prepareSilentRestartToReader();
    case XP_APP_BLE_RESTART_ARM:
      return 1;
    case XP_APP_BLE_RESTART_EXECUTE:
      finishSilentRestart();
      return 1;
  }
  return 0;
}

namespace bleturner::port {
namespace {
struct Label {
  char addr[18];
  char name[32];
};
static_assert(sizeof(RawEdge) == 12 && offsetof(RawEdge, atMs) == 8 && sizeof(KeyPress) == 3);
extern "C" {
bool board_ble_begin();
bool board_ble_end(uint32_t);
bool board_ble_running();
bool board_ble_stopping();
bool board_ble_linked();
bool board_ble_connecting();
bool board_ble_scanning();
void board_ble_poll();
bool board_ble_raw(RawEdge*);
bool board_ble_key(KeyPress*);
bool board_ble_arm(const char*);
void board_ble_scan(uint32_t);
bool board_ble_connect(const char*);
void board_ble_disconnect();
void board_ble_forget(const char*);
const char* board_ble_failure();
uint8_t board_ble_count(bool);
Label board_ble_peer(uint8_t, uint8_t);
bool board_ble_spawn();
Memo* board_ble_memo();
}
Peer peer(uint8_t kind, uint8_t index) {
  static Label label;
  label = board_ble_peer(kind, index);
  return {label.addr, label.name};
}
}  // namespace

bool compiledIn() { return true; }
bool begin() { return board_ble_begin(); }
bool end(uint32_t timeout) { return board_ble_end(timeout); }
bool running() { return board_ble_running(); }
bool stopping() { return board_ble_stopping(); }
bool connected() { return board_ble_linked(); }
bool connecting() { return board_ble_connecting(); }
ConnectionActivity connectionActivity() { return {connecting(), 0}; }
bool scanning() { return board_ble_scanning(); }
void poll() { board_ble_poll(); }
bool popRaw(RawEdge& out) { return board_ble_raw(&out); }
bool popKey(KeyPress& out) { return board_ble_key(&out); }
bool armBondedReconnect(uint8_t, const char* addr) { return addr && *addr && board_ble_arm(addr); }
Peer linked() { return peer(0, 0); }
void scan(uint32_t duration) { board_ble_scan(duration); }
bool connect(const char* addr) { return addr && board_ble_connect(addr); }
void disconnect() { board_ble_disconnect(); }
void forget(const char* addr) {
  if (addr) board_ble_forget(addr);
}
bool takeConnectFailure(char* out, size_t len) {
  const auto* reason = board_ble_failure();
  if (!reason) return false;
  if (out && len) snprintf(out, len, "%s", reason);
  return true;
}
uint8_t bondCount() { return board_ble_count(true); }
Peer bond(uint8_t index) { return peer(1, index); }
uint8_t foundCount() { return board_ble_count(false); }
Peer found(uint8_t index) { return peer(2, index); }
bool spawnStart() { return board_ble_spawn(); }
uint32_t nowMs() { return board_millis(); }
void sleepMs(uint32_t ms) { board_delay(ms); }
Memo& restartMemo() { return *board_ble_memo(); }
}  // namespace bleturner::port
