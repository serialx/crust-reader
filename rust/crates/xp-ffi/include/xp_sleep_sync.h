#pragma once
#include "xp_clippings.h"
#include "xp_sync_exchange.h"
#include "xp_ui_koreader.h"

#ifdef __cplusplus
extern "C" {
#endif

// Rust owns the path and position. Native options are sampled after joining.
typedef struct {
  XpSyncSpan path;
  XpSyncPosition local;
  bool rich, metadata, extended;
} XpSleepSnapshot;
bool xp_sleep_sync_lend();
void xp_sleep_sync_stage(bool pending);
void xp_sleep_sync_options(XpSleepSnapshot* out);
void xp_sleep_sync_write(XpSyncSpan xpath, float percentage, const XpSyncRich* rich, const XpSyncSpan* filename,
                         XpSyncSpan title, XpSyncSpan author);
void xp_sleep_sync_extended(const XpKoMetadata* fields);
void xp_sleep_sync_sidecar(const char* path, size_t cap);
void xp_sleep_sync_failed();
bool xp_sleep_sync_filename();
void* xp_sleep_sync_document(XpSleepUpload* upload, XpSyncSpan hash, XpSyncLoan* get);
bool xp_sleep_sync_clippings();
const XpClippingTransport* xp_sleep_sync_clip_open(void* slot, const void* document);
void xp_sleep_sync_clip_close(void* slot);

#ifdef XP_APP_TEST
// Host mapping oracle only.
typedef struct {
  bool lend_framebuffer;
  void (*stage)(bool pending);
  void (*options)(XpSleepSnapshot*);
  void (*write)(XpSyncSpan xpath, float percentage, const XpSyncRich*, const XpSyncSpan* filename, XpSyncSpan title,
                XpSyncSpan author);
  void (*extended)(const XpKoMetadata*);
  void (*sidecar)(const char* path, size_t cap);
  void (*failed)(void);
  bool (*filename)(void);
  // Copies the digest and lends both records and the document until Release.
  void* (*document)(XpSleepUpload*, XpSyncSpan hash, XpSyncLoan* get);
  bool (*clippings)(void);
  const XpClippingTransport* (*clip_open)(void* slot, const void* document);
  void (*clip_close)(void* slot);
} XpSleepSync;
#endif

#ifdef __cplusplus
}
#endif
