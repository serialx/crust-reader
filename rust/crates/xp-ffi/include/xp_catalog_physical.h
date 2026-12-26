#pragma once
#include <stddef.h>
#include <stdint.h>

#include "xp_http_transfer.h"
#include "xp_ui_catalog.h"

#ifdef __cplusplus
extern "C" {
#endif
// Named native leaves for the Rust catalog shell. Each leaf samples theme,
// radio or heap facts, or paints one native-only resource. No Rust targets.
typedef enum {
  XP_CATALOG_WIFI_CONNECTED = 0,
  XP_CATALOG_WIFI_ADDRESS = 1,
  XP_CATALOG_WIFI_RADIO_ON = 2,
} XpCatalogWifiQuery;
// One file transfer: the native client storage, file and disposition text,
// lent from the caller's stack for one synchronous call.
#define XP_CATALOG_TRANSFER_WORDS 160
typedef struct {
  void* client;
  void* file;
} XpCatalogTransfer;
// Writes only the screen, area, body font and safe rectangle. The caller
// provides both destinations for the duration of this synchronous sample.
typedef struct {
  int16_t hints;
  uint8_t touch, language, theme;
  bool omit_fonts;
} XpNetworkScreen;
XpNetworkScreen xp_native_network_screen(XpUiListStyle* list, XpUiRect* safe, bool picker);

typedef struct {
  int16_t (*header_offset)(void);
  uint8_t (*wifi)(uint8_t query);
  uint32_t (*heap)(uint8_t largest);
  // Construct and destroy the transfer storage; disposition is optional.
  void (*transfer_init)(void* storage, XpCatalogTransfer* out, uint8_t disposition);
  XpHttpBytes (*transfer_disposition)(const void* storage);
  void (*transfer_destroy)(void* storage);
  // MappedInputManager::wasHomeGesture with the Rust owner's Home action.
  uint8_t (*home_gesture)(uint8_t home);
  // Buffered paint only. Header with the optional search icon.
  void (*header)(const char* title, uint8_t search, XpUiRect content);
  void (*page_icon)(XpUiRect rect, uint8_t index);
  // Progress window: begin saves the clip, clips to the region and clears it;
  // end restores the clip. Null in band-only builds.
  void (*clip)(XpUiRect region, uint8_t begin);
  // QrUtils::encodeModules; a null bitmap logs the allocation failure.
  bool (*qr)(const uint8_t* text, size_t length, uint8_t version, uint8_t* bitmap, size_t bytes);
} XpCatalogPhysical;
extern const XpCatalogPhysical XP_CATALOG_PHYSICAL;
// The one display operation of the shell: renderer.displayWindow of the given
// region from the current frame buffer, for the download progress window.
// It reaches the Rust display HAL, like App.refresh.
void xp_native_catalog_window(XpUiRect region);
#ifdef __cplusplus
}
#endif
