#pragma once

#include "xp_xtc_owner.h"

#ifdef __cplusplus
extern "C" {
#endif

// One synchronous transaction. Native storage holds the HAL files and the
// checked pixel allocation until finish, including on partial opens.
// Cache is a borrowed NUL-terminated path. No leaf retains Rust buffers.
typedef struct {
  void (*init)(void*, const char* cache, bool thumb, int32_t height);
  void (*finish)(void*);
  bool (*directory)(void*, uint32_t op, XpBookBorrow path);
  uint8_t* (*prepare)(void*, size_t, XpBookXtcInfo, const XpBookXtcThumbnail*);
  bool (*available)(void*);
  int32_t (*read)(void*, uint8_t*, size_t);
  size_t (*copy_write)(void*, const uint8_t*, size_t);
  size_t (*write)(void*, const uint8_t*, size_t);
  void (*yield_now)(void*);
  void (*diagnostic)(void*, uint32_t, size_t);
} XpXtcImageLeaves;

// Returned by XpAppResources::xtc_storage. Both tables are static. Home
// queries band mode before each generation attempt, including an OOM retry.
typedef struct {
  const XpXtcLeaves* parser;
  const XpXtcImageLeaves* image;
  bool (*retry_oom)(void);
} XpHomeXtcLeaves;

extern const XpXtcImageLeaves xtcImageLeaves;
bool xp_xtc_image_exists(void*);
bool xp_xtc_image_open_source(void*);
bool xp_xtc_image_open_target(void*);
bool xp_xtc_image_open_output(void*);

// The owner may be null for an unloaded book. The caller supplies a writable
// OOM flag or null. The result still checks for an existing image first.
bool xp_xtc_owner_generate(XpXtcOwnerStorage*, const XpXtcImageLeaves*, const char* cache, size_t length, bool thumb,
                           int32_t height, bool* outOfMemory);

#ifdef __cplusplus
}
#endif
