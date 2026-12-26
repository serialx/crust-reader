#pragma once
#include "xp_ffi.h"

#ifdef __cplusplus
extern "C" {
#endif

// The visit, index and row buffers are owned directly by Rust.
typedef struct {
  bool (*open)(void*);
  uint32_t (*size)(const uint8_t*);
  uint8_t* (*resize)(void*, size_t);  // Host oracle only.
  void (*sleep_image_changed)(const char*);
  void (*cache_error)(const uint8_t*);
  void (*finish_delete)(void* cache, const uint8_t* failed_path);
  void (*lookup_oom)(void);
} XpLibraryStorage;
extern const XpLibraryStorage XP_LIBRARY_STORAGE;

#ifdef XP_APP_TEST
// Both paths have trailing NULs outside the span. A null owner means
// Recent only. Otherwise finish_delete releases the cache string storage
// before the Recent save, even when removing the source failed.
bool xp_library_list_remove(XpStoreBytes path, void* owner, XpStoreBytes cache);
#endif
#ifdef __cplusplus
}
#endif
