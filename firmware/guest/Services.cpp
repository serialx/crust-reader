#include <HalClock.h>
#include <HalStorage.h>
#include <TrustedTime.h>
#include <xp_http_transfer.h>

#include "SilentRestart.h"
#include "network/HttpTransfer.h"
#include "network/OtaUpdater.h"

extern "C" int64_t board_clock_floor(int64_t, bool ram);
extern "C" {
void board_ntp_start(bool rtc, bool restart);
bool board_ntp_done();
bool board_ntp_dirty();
bool board_set_calendar(const XpHalCalendar*, uint8_t);
}
extern "C" int64_t board_wall_time();
extern "C" void board_set_wall_time(int64_t);
extern "C" time_t time(time_t* out) {
  const time_t now = board_wall_time();
  if (out) *out = now;
  return now;
}

namespace trustedtime {
const XpHalTimeServices* readerServices() {
  static constexpr XpHalTimeServices table{board_wall_time, [] { return board_clock_floor(0, false); },
                                           [](int64_t t) { board_clock_floor(t, false); },
                                           [](int64_t t) { return board_clock_floor(t, true); }, board_set_wall_time};
  return &table;
}
void init() { xp_hal_time_init(readerServices()); }
void adopt(int64_t epoch) { xp_hal_time_adopt(readerServices(), epoch); }
void startSync() { board_ntp_start(false, false); }
XpHalSyncServices readerStartSync() {
  board_ntp_start(false, true);
  return {board_ntp_done, board_millis, board_delay};
}
bool syncNow(uint32_t timeout) {
  const auto clock = readerStartSync();
  return xp_hal_time_sync(readerServices(), &clock, timeout);
}
}  // namespace trustedtime
extern "C" void guest_clock_note() {
  if (board_ntp_dirty()) xp_hal_time_note(trustedtime::readerServices());
}
bool HalClock::syncFromNTP() {
  const XpHalClockSyncServices s{this,
                                 [](void*) { return board_connected(); },
                                 [](void*) { board_ntp_start(true, true); },
                                 board_ntp_done,
                                 board_delay,
                                 [](void* raw, XpHalCalendar* out) {
                                   const time_t now = board_wall_time();
                                   struct tm utc{};
                                   if (!gmtime_r(&now, &utc)) return false;
                                   *out = {uint16_t(utc.tm_year + 1900), uint8_t(utc.tm_mon + 1), uint8_t(utc.tm_mday),
                                           uint8_t(utc.tm_hour),         uint8_t(utc.tm_min),     uint8_t(utc.tm_sec)};
                                   static_cast<HalClock*>(raw)->lastReadMs = board_millis();
                                   return board_set_calendar(out, utc.tm_wday);
                                 },
                                 [](void*) {},
                                 [](void*, uint32_t event, uint32_t, uint32_t, uint32_t, uint32_t) {
                                   if (event == 1) LOG_INF("CLOCK", "Starting NTP sync");
                                   if (event == 2) LOG_INF("CLOCK", "RTC set to network time");
                                   if (event == 3) LOG_INF("CLOCK", "NTP sync timed out");
                                 }};
  return xp_hal_clock_sync(&state, &s);
}
const std::string& OtaUpdater::getLatestVersion() const { return latestVersion; }
void finishSilentRestart() {
  board_delay(50);
  board_restart();
}
#ifdef FLASH_BLOB_CACHE_EXTERNAL_BACKEND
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
}  // namespace FlashBlobCache::backend
#endif
extern "C" {
uint32_t xp_net_largest() { return heap_caps_get_largest_free_block(0); }
void xp_mode_scroll(const char* format, int32_t delta, uint16_t count) { LOG_DBG("RUI", format, int(delta), count); }
void xp_mode_scene_error(const char* format) { LOG_ERR("RUI", format, "NetworkModeSelection"); }
bool xp_opds_ensure(const char* path) { return Storage.ensureDirectoryExists(path); }
bool xp_opds_open(void* slot, const char* path) { return Storage.openFileForRead("OPDS", path, *new (slot) HalFile); }
bool xp_opds_clear_directory(const char* path) { return Storage.removeDir(path); }
}
void board_md5_hex(const uint8_t* data, size_t n, char* out) {
  constexpr char hex[] = "0123456789abcdef";
  uint8_t digest[16];
  md5_context_t md5;
  esp_rom_md5_init(&md5);
  esp_rom_md5_update(&md5, data, n);
  esp_rom_md5_final(digest, &md5);
  for (size_t i = 0; i < sizeof(digest); ++i) {
    out[2 * i] = hex[digest[i] >> 4];
    out[2 * i + 1] = hex[digest[i] & 15];
  }
  out[32] = 0;
}

extern "C" int64_t crust_tls_epoch() { return xp_hal_time_now(trustedtime::readerServices()); }
