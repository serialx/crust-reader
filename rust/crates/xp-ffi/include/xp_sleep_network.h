#pragma once
#include <stdbool.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
  bool (*connected)(void);
  bool (*battery)(uint16_t*);
  void (*station)(void);
  int16_t (*scan)(void);
  void (*ssid)(int16_t, char out[33]);
  int32_t (*rssi)(int16_t);
  void (*scan_delete)(void);
  void (*configure)(void);
  void (*disconnect)(void);
  void (*begin)(const char*, const char*);
  uint32_t (*millis)(void);
  void (*delay)(uint32_t);
  void (*disable_sleep)(void);
  void (*start_sync)(void);
  void (*unreadable)(void);
  void (*low)(uint16_t);
  void (*no_network)(void);
  void (*timeout)(void);
} XpSleepRadio;

// All loans end on return. Only attempted survives, shared by plugin delivery and book sync.
bool xp_sleep_network_join(const XpSleepRadio* radio, bool allowed, bool* attempted, void (*popup)(void));

#ifdef __cplusplus
}
#endif
