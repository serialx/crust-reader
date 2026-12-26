#pragma once

#include <cstdint>
#include <cstdlib>
#include <cstring>

using nvs_handle_t = uint32_t;
constexpr int ESP_OK = 0, ESP_ERR_NVS_NOT_FOUND = 11, NVS_READWRITE = 7;

// One process per case. A void primitive has no recoverable error channel.
// For those three, stop at the call and check the exact prefix observed so far.
inline char events[128]{};
inline unsigned count;
inline char fault;
inline bool held, opened, pending;
inline uint8_t backing;
inline void check(bool condition) {
  if (!condition) std::_Exit(1);
}
inline void event(char op) {
  check(count < sizeof(events) - 1);
  events[count++] = op;
}
struct ObservedMutex {
  void lock() {
    check(!held);
    event('L');
    if (fault == 'L') std::_Exit(strcmp(events, "L") != 0);
    held = true;
  }
  void unlock() {
    check(held && !opened);
    event('U');
    held = false;
  }
};
inline int nvs_open(const char* name, int mode, nvs_handle_t* handle) {
  check(held && !opened && !strcmp(name, "devid") && mode == NVS_READWRITE);
  event('O');
  if (fault == 'O') return -1;
  opened = true;
  *handle = 51;
  return ESP_OK;
}
inline int nvs_get_blob(nvs_handle_t h, const char* key, void* out, size_t* length) {
  check(held && opened && h == 51 && !strcmp(key, "secret") && *length == 32);
  event('R');
  memset(out, backing, 32);
  if (fault == 'E') return -1;
  if (fault == 'S') *length = 31;
  if (fault == 'B') *length = 33;
  return backing ? ESP_OK : ESP_ERR_NVS_NOT_FOUND;
}
inline void esp_fill_random(void* out, size_t length) {
  check(held && opened && !backing && length == 32);
  event('G');
  if (fault == 'G') std::_Exit(strcmp(events, "LORG") != 0);
  memset(out, 29, length);
}
inline int nvs_set_blob(nvs_handle_t h, const char* key, const void* in, size_t length) {
  check(held && opened && h == 51 && !strcmp(key, "secret") && length == 32);
  for (size_t i = 0; i < length; ++i) check(static_cast<const uint8_t*>(in)[i] == 29);
  event('W');
  pending = fault != 'W';
  return pending ? ESP_OK : -1;
}
inline int nvs_commit(nvs_handle_t h) {
  check(held && opened && h == 51 && pending);
  event('C');
  if (fault == 'C') return -1;
  backing = 29;
  return ESP_OK;
}
inline void nvs_close(nvs_handle_t h) {
  check(held && opened && h == 51);
  event('X');
  if (fault == 'X') std::_Exit(strcmp(events, "LORX") != 0);
  pending = opened = false;
}
