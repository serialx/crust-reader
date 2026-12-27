#pragma once
#include "xp_app.h"
#include "xp_ui_network.h"
#ifdef __cplusplus
extern "C" {
#endif

typedef enum {
  XP_WIFI_LOG_EXIT_START,
  XP_WIFI_LOG_SCAN_DELETE,
  XP_WIFI_LOG_SCAN_DELETED,
  XP_WIFI_LOG_EXIT_END,
  XP_WIFI_LOG_AUTO_ATTEMPT,
  XP_WIFI_LOG_SAVED,
  XP_WIFI_LOG_HIDDEN_SAVED,
  XP_WIFI_LOG_CONNECTED,
  XP_WIFI_LOG_AUTO_FAILURE,
  XP_WIFI_LOG_MANUAL,
  XP_WIFI_LOG_SNAPSHOT_OOM,
  XP_WIFI_LOG_SCENE_OOM,
  XP_WIFI_LOG_INVALID_SCENE
} XpWifiDiagnostic;
typedef struct {
  void (*resource_lock)(void*, uint8_t acquire);
#ifndef ARDUINO
  // Host observers inject a screen without a device renderer.
  void (*screen_facts)(void*, XpUiWifiLayout*);
#endif
  int32_t (*read_mac)(uint8_t out[6]);
  void (*station_mode)(void);
  void (*disconnect)(void);
  void (*scan_begin)(void);
  int32_t (*scan_complete)(void);
  void (*scan_ssid)(uint32_t, char out[33]);
  int32_t (*scan_rssi)(uint32_t);
  uint8_t (*scan_encrypted)(uint32_t);
  void (*scan_delete)(void);
  void (*connect)(const char* ssid, const char* password, uint8_t use_password);
  int32_t (*connection_status)(void);
#ifndef ARDUINO
  void (*connection_ip)(char out[16]);
  void (*connected_diagnostic)(void);
#endif
  uint8_t (*clock_available)(void);
  uint8_t (*clock_sync)(void);
  void (*trusted_time_start)(void);
#ifndef ARDUINO
  void (*diagnostic)(XpWifiDiagnostic, XpAppText text, uint32_t bytes);
#endif
} XpWifiPhysical;
extern const XpWifiPhysical XP_WIFI_PHYSICAL;

void* xp_wifi_mutex_create(void);
void xp_wifi_mutex_destroy(void* mutex);

// Visible rows in result order. Icons point to static 32x32 Mask1 data.
typedef struct {
  const uint8_t* icons[5];
  uint16_t keys[5][2];
  uint16_t count;
} XpNetworkModeRows;

typedef struct {
  void (*layout)(void*, XpUiSettingsLayout*);
  XpNetworkModeRows (*rows)(void*);
  void (*scroll_diagnostic)(int32_t delta, uint16_t count);
  void (*scene_diagnostic)(uint8_t invalid);

} XpNetworkModesPhysical;
extern const XpNetworkModesPhysical XP_NETWORK_MODES_PHYSICAL;
#ifdef __cplusplus
}
#endif
