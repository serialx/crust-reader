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

extern "C" const XpClippingTransport* xp_reader_clipping_open(void*, const void*);
extern "C" void xp_reader_clipping_close(void*);

namespace {
std::optional<KOReaderProgress> mapped;

struct Upload {
#if CONFIG_IDF_TARGET_ESP32C3
  RenderLock lock;
#endif
  KOReaderProgress local = std::move(*mapped);
  std::string hash;
  KOReaderProgress remote{};
};

Upload& state(XpSleepUpload& upload) { return *std::launder(reinterpret_cast<Upload*>(upload.storage)); }
}  // namespace

void syncEngine::cancelSleepSync() { mapped.reset(); }

bool syncEngine::sleepSyncPending() { return mapped.has_value(); }

const XpSleepSync XP_SLEEP_SYNC{
#if !CONFIG_IDF_TARGET_ESP32C3 && !FREEINK_BAND_ONLY
    .lend_framebuffer = true,
#else
    .lend_framebuffer = false,
#endif
    .stage =
        [](bool pending) {
          if (pending)
            mapped.emplace();
          else
            mapped.reset();
        },
    .options =
        [](XpSleepSnapshot* out) {
          out->rich = KOREADER_STORE.supportsRichProgress();
          out->metadata = KOREADER_STORE.getSendMetadata();
          out->extended = KOREADER_STORE.supportsExtendedMetadata();
        },
    .write =
        [](XpSyncSpan xpath, float percentage, const XpSyncRich* rich, const XpSyncSpan* filename, XpSyncSpan title,
           XpSyncSpan author) {
          auto& progress = *mapped;
          progress.progress.assign(reinterpret_cast<const char*>(xpath.data), xpath.len);
          progress.percentage = percentage;
          if (rich) {
            auto& position = progress.position.emplace();
            position.pctQ = rich->pct;
            position.spineIndex = rich->spine;
            position.pageNumber = rich->page;
            position.totalPages = rich->pages;
            if (rich->has_paragraph) position.paragraphIndex = rich->paragraph;
            position.xpath = progress.progress;
          }
          if (filename) {
            auto& meta = progress.metadata.emplace();
            meta.filename.assign(reinterpret_cast<const char*>(filename->data), filename->len);
            meta.title.assign(reinterpret_cast<const char*>(title.data), title.len);
            meta.authors.assign(reinterpret_cast<const char*>(author.data), author.len);
          }
        },
    .extended =
        [](const XpKoMetadata* fields) {
          if (!fields) {
            LOG_DBG("SYNC", "Could not read extended EPUB metadata; sending core metadata only");
            return;
          }
          auto& meta = *mapped->metadata;
          meta.isbn.assign(reinterpret_cast<const char*>(fields->isbn.data), fields->isbn.len);
          meta.asin.assign(reinterpret_cast<const char*>(fields->asin.data), fields->asin.len);
          meta.series.assign(reinterpret_cast<const char*>(fields->series.data), fields->series.len);
          if (fields->has_index) meta.seriesIndex = fields->index;
        },
    .sidecar = [](const char* path,
                  size_t cap) { Storage.readBoundedFile("SYNC", path, cap, mapped->metadata->extraJson); },
    .failed =
        [] {
          LOG_ERR("SYNC", "Sync on sleep: could not load the book");
          syncEngine::cancelSleepSync();
        },
    .filename = [] { return KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::FILENAME; },
    .document = [](XpSleepUpload* upload, XpSyncSpan hash, XpSyncLoan* get) -> void* {
      auto& io = state(*upload);
      io.hash.assign(reinterpret_cast<const char*>(hash.data), hash.len);
      get->hash = syncSpan(io.hash);
      get->document = &io.hash;
      get->record = &io.remote;
      return &io.local;
    },
    .clippings = [] { return KOREADER_STORE.getSyncClippings(); },
    .clip_open = xp_reader_clipping_open,
    .clip_close = xp_reader_clipping_close,
};

bool syncEngine::syncOnSleep(XpSleepUpload& upload) {
  if (!mapped) return false;
  static_assert(sizeof(Upload) <= sizeof(upload.storage) && alignof(Upload) <= alignof(XpSleepUpload));
  new (&upload.storage) Upload;
  mapped.reset();
  return true;
}

void syncEngine::releaseSleepUpload(XpSleepUpload& upload) { state(upload).~Upload(); }
