#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif
// Named native storage and radio leaves for the Rust plugin catalog and
// Plugin Hub owners (app/catalog/plugins). Each leaf is one HalStorage or
// WiFi call with the same arguments as the native activities used. Paths
// are NUL-terminated. No leaf calls into Rust.
typedef struct {
  bool (*exists)(const char* path);
  bool (*mkdir)(const char* path);
  bool (*remove)(const char* path);
  // Storage.rmdir: removes an empty directory only.
  bool (*rmdir)(const char* path);
  // Storage.writeFile with the given bytes (atomic temporary and replace).
  bool (*write)(const char* path, const uint8_t* bytes, size_t length);
  // Storage.replaceFile(from, to).
  bool (*replace)(const char* from, const char* to);
  // WiFi.disconnect(true) then WiFi.mode(WIFI_OFF).
  void (*radio_off)(void);
} XpPluginPhysical;
extern const XpPluginPhysical XP_PLUGIN_PHYSICAL;
#ifdef __cplusplus
}
#endif
