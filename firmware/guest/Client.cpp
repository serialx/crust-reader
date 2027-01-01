// Tables whose fields still refer to guest types. The radio owner supplies
// the transports when that service is included.
#include <HalClock.h>
#include <xp_network_owner.h>
#include "activities/browser/OpdsBrowserNative.h"
#include "network/OpdsHttpPhysical.h"
#include <new>
extern "C" void* xp_wifi_mutex_create() {
  auto* lock = new (std::nothrow) BoardLock{};
  return lock ? board_lock_init(lock) : nullptr;
}
extern "C" void xp_wifi_mutex_destroy(void* value) {
  auto* lock = static_cast<BoardLock*>(value);
  if (lock) board_lock_drop(lock);
  delete lock;
}
const XpWifiPhysical XP_WIFI_PHYSICAL{
    [](void* raw, uint8_t take) {
      auto* lock = static_cast<BoardLock*>(raw);
      if (take) board_lock_take(lock, UINT32_MAX);
      else board_lock_give(lock);
    },
    [](uint8_t* mac) -> int32_t { board_mac(mac); return 0; },
    [] {}, [] { board_disconnect(false); }, [] {},
    []() -> int32_t { return -2; },
    [](uint32_t, char* name) { name[0] = 0; },
    [](uint32_t) -> int32_t { return 0; },
    [](uint32_t) -> uint8_t { return 0; },
    [] {}, [](const char*, const char*, uint8_t) {},
    []() -> int32_t { return 6; },
    []() -> uint8_t { return halClock.isAvailable(); },
    []() -> uint8_t { return 0; }, [] {}};
const XpOpdsBrowser XP_OPDS_BROWSER{
    [](const uint8_t* data, size_t n, uint8_t* output) { board_sha256(data, n, output); },
    [](uint8_t*) -> size_t { return 0; },
    [](const uint8_t*, const uint8_t*, uint8_t*) { return false; }, "", "", "", ""};
const XpOpdsHttp XP_OPDS_HTTP{
    [](void*, size_t, const XpHttpLeaves**) -> void* { return nullptr; },
    [](void*) {}, [](void*, bool) -> XpHttpBytes { return {}; },
    [](void*, size_t, XpHttpBytes*, XpHttpBytes*) { return false; }, [](void*) {},
    [](void*) -> void* { return nullptr; }};
