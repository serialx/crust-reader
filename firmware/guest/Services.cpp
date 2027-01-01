#include <HalClock.h>
#include <HalStorage.h>
#include <TrustedTime.h>
#include <xp_http_transfer.h>
#include "network/HttpTransfer.h"
#include "network/OtaUpdater.h"
#include "SilentRestart.h"

extern "C" int64_t board_clock_floor(int64_t, bool ram);
extern "C" int64_t board_wall_time();
extern "C" void board_set_wall_time(int64_t);
extern "C" time_t time(time_t* out) {
  const time_t now = board_wall_time();
  if (out) *out = now;
  return now;
}

namespace trustedtime {
const XpHalTimeServices* readerServices() {
  static constexpr XpHalTimeServices table{
      board_wall_time,
      [] { return board_clock_floor(0, false); },
      [](int64_t t) { board_clock_floor(t, false); },
      [](int64_t t) { return board_clock_floor(t, true); },
      board_set_wall_time};
  return &table;
}
void init() { xp_hal_time_init(readerServices()); }
void adopt(int64_t epoch) { xp_hal_time_adopt(readerServices(), epoch); }
XpHalSyncServices readerStartSync() { return {[] { return false; }, board_millis, board_delay}; }
}
namespace httptransfer {
const XpHttpLeaves& leaves() {
  static constexpr XpHttpLeaves offline{};
  return offline;
}
}
const std::string& OtaUpdater::getLatestVersion() const { return latestVersion; }
bool prepareSilentRestartToHome() { return false; }
bool prepareSilentRestartToSettings() { return false; }
bool prepareSilentRestartToReader() { return false; }
void finishSilentRestart() { board_restart(); }

extern "C" uint32_t board_font(uint32_t, uint32_t, const void*, uint32_t);
namespace FlashBlobCache::backend {
bool open(uint32_t* size) {
  *size = board_font(0, 0, nullptr, 0);
  return *size != 0;
}
bool read(uint32_t offset, void* data, uint32_t n) { return board_font(1, offset, data, n); }
bool erase(uint32_t offset, uint32_t n) { return board_font(2, offset, nullptr, n); }
bool write(uint32_t offset, const void* data, uint32_t n) { return board_font(3, offset, data, n); }
const uint8_t* map(uint32_t offset, uint32_t n, uint32_t* handle) {
  *handle = board_font(4, offset, nullptr, n);
  return reinterpret_cast<const uint8_t*>(*handle);
}
void unmap(uint32_t handle) { board_font(5, handle, nullptr, 0); }
}

extern "C" {
bool board_connected() { return false; }
bool board_has_address() { return false; }
bool board_wifi_active() { return false; }
void board_wifi_awake() {}
void board_disconnect(bool) {}
uint8_t board_ble_restart(uint8_t, uint8_t) { return 0; }
bool board_sleep(bool, uintptr_t*, uint8_t) { return false; }
int32_t xp_net_status() { return 6; }
uint32_t xp_net_largest() { return heap_caps_get_largest_free_block(0); }
void xp_mode_scroll(const char* format, int32_t delta, uint16_t count) { LOG_DBG("RUI", format, int(delta), count); }
void xp_mode_scene_error(const char* format) { LOG_ERR("RUI", format, "NetworkModeSelection"); }
bool xp_opds_ensure(const char* path) { return Storage.ensureDirectoryExists(path); }
bool xp_opds_open(void* slot, const char* path) { return Storage.openFileForRead("OPDS", path, *static_cast<HalFile*>(slot)); }
bool xp_opds_clear_directory(const char* path) { return Storage.removeDir(path); }
}
extern "C" void* board_client_open(bool) { return nullptr; }
extern "C" void board_client_close(void*) {}
void board_md5_hex(const uint8_t* data, size_t n, char* out) {
  constexpr char hex[] = "0123456789abcdef";
  uint8_t digest[16];
  md5_context_t md5;
  esp_rom_md5_init(&md5);
  esp_rom_md5_update(&md5, data, n);
  esp_rom_md5_final(digest, &md5);
  for (size_t i = 0; i < sizeof(digest); ++i) {
    out[2*i] = hex[digest[i] >> 4];
    out[2*i+1] = hex[digest[i] & 15];
  }
  out[32] = 0;
}
