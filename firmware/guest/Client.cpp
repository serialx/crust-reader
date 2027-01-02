// Tables whose fields still refer to guest types. The radio owner supplies
// the transports when that service is included.
#include <HalClock.h>
#include <TrustedTime.h>
#include <xp_network_owner.h>

#include <new>

#include "activities/browser/OpdsBrowserNative.h"
#include "network/OpdsHttpPhysical.h"
extern "C" void* xp_wifi_mutex_create() {
  auto* lock = new (std::nothrow) BoardLock{};
  return lock ? board_lock_init(lock) : nullptr;
}
extern "C" void xp_wifi_mutex_destroy(void* value) {
  auto* lock = static_cast<BoardLock*>(value);
  if (lock) board_lock_drop(lock);
  delete lock;
}
extern "C" {
bool board_station();
void board_scan_begin();
int32_t board_scan_complete();
void board_scan_name(uint32_t, char*);
int32_t board_scan_rssi(uint32_t);
uint8_t board_scan_encrypted(uint32_t);
void board_scan_delete();
void board_join(const char*, const char*, uint8_t);
int32_t xp_net_status();
}
const XpWifiPhysical XP_WIFI_PHYSICAL{[](void* raw, uint8_t take) {
                                        auto* lock = static_cast<BoardLock*>(raw);
                                        if (take)
                                          board_lock_take(lock, UINT32_MAX);
                                        else
                                          board_lock_give(lock);
                                      },
                                      [](uint8_t* mac) -> int32_t {
                                        board_mac(mac);
                                        return 0;
                                      },
                                      [] { board_station(); },
                                      [] { board_disconnect(false); },
                                      board_scan_begin,
                                      board_scan_complete,
                                      board_scan_name,
                                      board_scan_rssi,
                                      board_scan_encrypted,
                                      board_scan_delete,
                                      [](const char* name, const char* key, uint8_t auth) {
                                        // A saved credential may be tried before the first scan.
                                        if (!board_station()) return;
                                        board_disconnect(false);
                                        board_delay(100);
                                        board_join(name, key, auth);
                                      },
                                      []() -> int32_t {
#ifdef CROSSPOINT_UI_ORACLE
                                        return uiOracleWifiConnectionStatus(xp_net_status());
#else
                                        return xp_net_status();
#endif
                                      },
                                      []() -> uint8_t { return halClock.isAvailable(); },
                                      []() -> uint8_t { return halClock.syncFromNTP(); },
                                      trustedtime::startSync};
const XpOpdsBrowser XP_OPDS_BROWSER{
    [](const uint8_t* data, size_t n, uint8_t* output) { board_sha256(data, n, output); },
    [](uint8_t*) -> size_t { return 0; },
    [](const uint8_t*, const uint8_t*, uint8_t*) { return false; },
    "https://lcp.freeink.org/fulfill",
    "https://lcp.freeink.org/unlock",
    "https://lcp.freeink.org/enroll",
    ""};

#include "activities/util/DetailsSurface.h"
extern "C" bool xp_opds_cover_taken() { return takeDetailsCover(); }
extern "C" const char* xp_opds_version() { return CROSSPOINT_VERSION; }
