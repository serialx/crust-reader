#pragma once
#include "xp_settings.h"
#ifdef __cplusplus
extern "C" {
#endif

// Rust holds the row lock only while copying. Visitors must not retain spans or reenter.
typedef void (*XpWifiCopy)(void*, XpStoreBytes, XpStoreBytes);
bool xp_wifi_store_load(void);
size_t xp_wifi_store_count(void);
bool xp_wifi_store_find(XpStoreBytes, void*, XpWifiCopy);
bool xp_wifi_store_at(size_t, void*, XpWifiCopy);
void xp_wifi_store_last(void*, XpWifiCopy);
// File buffer is a native String in caller storage. read borrows it until destroy.
typedef int (*XpWifiBase64)(uint8_t*, size_t, size_t*, const uint8_t*, size_t);
typedef struct {
  void (*lock)(bool file, bool acquire);
  void (*init)(void*);
  void (*destroy)(void*);
  bool (*exists)(void);
  XpStoreBytes (*read)(void*);
  void (*mkdir)(void);
  bool (*append)(void*, const uint8_t*, size_t);
  bool (*write)(void*);
  const uint8_t* (*key)(void);
  XpWifiBase64 encode, decode;
  void (*log)(uint32_t, size_t, size_t);
} XpWifiStorage;
extern const XpWifiStorage XP_WIFI_STORAGE;
#ifdef __cplusplus
}
#endif
