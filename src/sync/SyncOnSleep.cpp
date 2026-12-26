#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <Logging.h>
#include <SyncBridge.h>
#include <xp_sleep_sync.h>

#include <optional>
#include <utility>

#include "SyncEngine.h"
#include "activities/RenderLock.h"

namespace {
bool pending;
// Rust initializes this storage only after a successful mapping. The
// synchronous upload drops the value before releasing the render guard.
alignas(8) unsigned char staged[sizeof(uintptr_t) * 80];

struct Upload {
#if CONFIG_IDF_TARGET_ESP32C3
  RenderLock lock;
#endif
};

Upload& state(XpSleepUpload& upload) { return *std::launder(reinterpret_cast<Upload*>(upload.storage)); }
}  // namespace

void syncEngine::cancelSleepSync() { pending = false; }

bool syncEngine::sleepSyncPending() { return pending; }

extern "C" {
bool xp_sleep_sync_lend() {
#if !CONFIG_IDF_TARGET_ESP32C3 && !FREEINK_BAND_ONLY
  return true;
#else
  return false;
#endif
}
void xp_sleep_sync_stage(bool value) { pending = value; }
void* xp_sleep_sync_local() { return staged; }
void xp_sleep_sync_options(XpSleepSnapshot* out) {
  out->rich = KOREADER_STORE.supportsRichProgress();
  out->metadata = KOREADER_STORE.getSendMetadata();
  out->extended = KOREADER_STORE.supportsExtendedMetadata();
}
void xp_sleep_sync_missing_metadata() {
  LOG_DBG("SYNC", "Could not read extended EPUB metadata; sending core metadata only");
}
void xp_sleep_sync_failed() {
  LOG_ERR("SYNC", "Sync on sleep: could not load the book");
  syncEngine::cancelSleepSync();
}
bool xp_sleep_sync_filename() { return KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::FILENAME; }
bool xp_sleep_sync_clippings() { return KOREADER_STORE.getSyncClippings(); }
}

bool syncEngine::syncOnSleep(XpSleepUpload& upload) {
  if (!pending) return false;
  static_assert(sizeof(Upload) <= sizeof(upload.storage) && alignof(Upload) <= alignof(XpSleepUpload));
  new (&upload.storage) Upload;
  pending = false;
  return true;
}

void syncEngine::releaseSleepUpload(XpSleepUpload& upload) { state(upload).~Upload(); }
