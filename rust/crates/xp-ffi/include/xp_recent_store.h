#pragma once
#include "xp_settings.h"

#ifdef __cplusplus
extern "C" {
#endif

// Synchronous physical leaves. The caller owns the String storage and all
// spans. read returns bytes valid until destroy. No leaf may reenter Rust.
typedef struct {
  void (*lock)(bool acquire);
  bool (*exists)(const uint8_t* path);
  XpStoreBytes (*read)(void* buffer);
  void (*init)(void* buffer);
  void (*destroy)(void* buffer);
  bool (*append)(void* buffer, const uint8_t* data, size_t len);
  void (*mkdir)(void);
  bool (*write)(void* buffer);
  void (*log)(uint32_t event, size_t value, XpStoreBytes path);
} XpRecentStorage;
extern const XpRecentStorage XP_RECENT_STORAGE;

bool xp_recent_load(void);
bool xp_recent_save(void);
bool xp_recent_prune(void);
// Input spans are independent of the store and borrowed only until return.
void xp_recent_add(XpStoreBytes path, XpStoreBytes title, XpStoreBytes author, XpStoreBytes cover);
bool xp_recent_remove(XpStoreBytes path);
// Returns the count. If in range, fills four NUL-terminated views (unless
// out is null). Exclude mutations until the last use of these views.
size_t xp_recent_at(size_t index, XpStoreBytes* out);

#ifdef __cplusplus
}
#endif
