#include <xp_sleep_sync.h>

#include <cstdlib>

// fd624d61d:test/cmake/xp_ffi_host.cpp:280,291. Pulled in by the old
// archive's Settings and Wi-Fi objects, unused by the plugin fixture.
struct XpWifiMutex {
  void* (*create)(void);
  void (*destroy)(void*);
};
extern "C" __attribute__((weak)) const XpWifiMutex XP_WIFI_MUTEX = {};
extern "C" __attribute__((weak)) size_t xp_settings_folders_sort(void*) { std::abort(); }

// fd624d61d:rust/crates/xp-ffi/include/xp_sync_exchange.h:45-65.
// The plugin service never opens the exchange or its HTTP transport.
struct XpExtensionHttp;
typedef struct {
  const XpProgressClient* progress;
  const XpExtensionHttp* http;
  bool (*exists)(const char*);
  XpSyncSpan (*read)(void*, const char*, const char*, size_t);
  void (*release)(void*);
  void (*sidecar)(void*, const char*, const char*, size_t);
  void (*mkdir)(const char*);
  bool (*save)(const char*, XpSyncSpan);
  bool (*open)(void*, const char*);
  size_t (*size)(void*);
  int (*read_at)(void*, size_t, uint8_t*, size_t);
  void (*close)(void*);
  void (*mac)(uint8_t*);
  const XpHalTimeServices* (*time)(void);
  XpHalClock* (*clock)(XpHalClockServices*);
  uint32_t (*age)(void);
  float (*percentage)(const void*);
  void (*set_document)(void*, const void*);
  void (*log)(uint8_t, int);
} XpSyncExchange;

// fd624d61d:test/cmake/xp_ffi_host.cpp:423-424, 436, 442.
// Only the historical archive still imports these tables.
extern "C" __attribute__((weak)) const XpSyncExchange XP_SYNC_EXCHANGE = {};
extern "C" __attribute__((weak)) const XpSleepSync XP_SLEEP_SYNC = {};
extern "C" {
extern __attribute__((weak)) const uintptr_t XP_OPDS_STORAGE[21] = {};
extern __attribute__((weak)) const uintptr_t XP_OPDS_STORES[15] = {};
}
