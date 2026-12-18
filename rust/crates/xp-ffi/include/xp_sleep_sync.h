#pragma once
#include "xp_ui_koreader.h"

#ifdef __cplusplus
extern "C" {
#endif

// The pending book lends its path until failure or upload. All other spans
// are copied synchronously into the native request. No leaf calls Rust.
typedef struct {
  XpSyncSpan path;
  XpSyncPosition local;
  bool rich, metadata, extended;
} XpSleepSnapshot;
typedef struct {
  bool lend_framebuffer;
  bool (*snapshot)(XpSleepSnapshot*);
  void (*write)(XpSyncSpan xpath, float percentage, const XpSyncRich*, const XpSyncSpan* filename, XpSyncSpan title,
                XpSyncSpan author);
  void (*extended)(const XpKoMetadata*);
  void (*sidecar)(const char* path, size_t cap);
  void (*failed)(void);
} XpSleepSync;
extern const XpSleepSync XP_SLEEP_SYNC;

#ifdef __cplusplus
}
#endif
