#pragma once
#include <fcntl.h>

#include <algorithm>
#include <cassert>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <string>
#include <utility>

using oflag_t = int;
using std::min;
#define PROGMEM
#define DRAM_ATTR
#define IRAM_ATTR
#define memcpy_P memcpy
inline uint8_t pgm_read_byte(const uint8_t* p) { return *p; }

struct Print {
  virtual ~Print() = default;
  int writeError = 0;
  virtual size_t write(uint8_t) = 0;
  virtual size_t write(const uint8_t*, size_t) = 0;
};

struct GuestText : std::string {
  using std::string::string;
  GuestText() = default;
  GuestText(std::string s) : std::string(std::move(s)) {}
  bool reserve(size_t n) {
    std::string::reserve(n);
    return capacity() >= n;
  }
  bool endsWith(const char* suffix) const { return ends_with(suffix); }
  operator const char*() const { return c_str(); }
  bool concat(const char* data, size_t n) {
    if (!data || n > max_size() - size()) return false;
    append(data, n);
    return true;
  }
};

struct BoardGuard {
  uintptr_t state;
};
struct BoardLock {
  void* handle;
};
constexpr uint32_t MALLOC_CAP_INTERNAL = 1 << 11, MALLOC_CAP_8BIT = 4, MALLOC_CAP_SPIRAM = 1 << 10,
                   MALLOC_CAP_DEFAULT = 1 << 12;
extern "C" {
uint32_t board_millis();
void board_delay(uint32_t);
void board_mac(uint8_t*);
bool board_power_pressed();
[[noreturn]] void board_restart();
void board_enter(BoardGuard*);
void board_leave(BoardGuard*);
BoardLock* board_lock_init(BoardLock*);
bool board_lock_take(BoardLock*, uint32_t);
void board_lock_give(BoardLock*);
void* heap_caps_malloc(size_t, uint32_t);
void* heap_caps_realloc(void*, size_t, uint32_t);
void heap_caps_free(void*);
size_t heap_caps_get_free_size(uint32_t);
size_t heap_caps_get_minimum_free_size(uint32_t);
size_t heap_caps_get_total_size(uint32_t);
size_t heap_caps_get_largest_free_block(uint32_t);
int board_base64_decode(uint8_t*, size_t, size_t*, const uint8_t*, size_t);
int board_base64_encode(uint8_t*, size_t, size_t*, const uint8_t*, size_t);
bool board_connected();
bool board_has_address();
bool board_wifi_active();
void board_wifi_awake();
void board_disconnect(bool);
}
void logPrintf(const char*, const char*, const char*, ...);
#define LOG_DBG(...) logPrintf("DBG", __VA_ARGS__)
#define LOG_INF(...) logPrintf("INF", __VA_ARGS__)
#define LOG_ERR(...) logPrintf("ERR", __VA_ARGS__)
using BoardLockHandle = BoardLock*;
constexpr int O_WRITE = O_WRONLY, O_AT_END = 0x100000;
struct md5_context_t {
  uint32_t words[22];
};
extern "C" {
void esp_rom_md5_init(md5_context_t*);
void esp_rom_md5_update(md5_context_t*, const uint8_t*, uint32_t);
void esp_rom_md5_final(uint8_t*, md5_context_t*);
uint32_t esp_rom_crc32_le(uint32_t, const uint8_t*, uint32_t);
BoardLock* board_recursive(BoardLock*);
void board_lock_drop(BoardLock*);
uint32_t board_random();
void board_fill_random(void*, size_t);
}
inline long board_random_below(long n) { return n > 0 ? board_random() % n : 0; }
inline bool esp_ptr_in_drom(const void* p) { return uintptr_t(p) >= 0x3c000000 && uintptr_t(p) < 0x3c800000; }
#include <functional>
class GuestCaches {
 public:
  struct Sink {
    const char* name;
    int priority;
    std::function<size_t(size_t)> release;
  };
  void registerSink(Sink);
  bool ensureFree(size_t);
  size_t freeBytes() const { return heap_caps_get_free_size(0); }

 private:
  Sink sinks[4]{};
  unsigned count = 0;
};
GuestCaches& guestCaches();

extern "C" bool board_sha256(const uint8_t*, size_t, uint8_t*);
extern "C" bool board_wrap(const void*);
extern "C" void* board_client_open(bool);
extern "C" void board_client_close(void*);
void board_md5_hex(const uint8_t*, size_t, char*);

#if !FREEINK_MCU_C3
extern "C" bool board_probe_panel();
extern "C" uint16_t board_chip_revision();
#endif
