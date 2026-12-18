#include <CrossPointPosition.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderDocumentId.h>
#include <KOReaderSyncClient.h>
#include <Logging.h>
#include <SyncBridge.h>
#include <xp_sleep_sync.h>

#include <optional>
#include <utility>

#include "SyncEngine.h"
#include "SyncRequest.h"
#include "activities/RenderLock.h"
#include "clippings/ClippingSync.h"

namespace {
struct SleepBook {
  std::string path;
  std::string account;
  CrossPointPosition position;
  KOReaderProgress progress;
};
// Lives only between the reader's pre-sleep hook and syncOnSleep().
std::optional<SleepBook> sleepBook;
}  // namespace

void syncEngine::noteSleepBook(const std::string& bookPath, const CrossPointPosition& position) {
  sleepBook = SleepBook{bookPath, SyncRequest::account(), position, {}};
}

void syncEngine::sleepBookMoved(const std::string& from, const std::string& to) {
  if (sleepBook && sleepBook->path == from) sleepBook->path = to;
}

void syncEngine::cancelSleepSync() { sleepBook.reset(); }

bool syncEngine::sleepSyncPending() { return sleepBook.has_value(); }

const XpSleepSync XP_SLEEP_SYNC{
#if !CONFIG_IDF_TARGET_ESP32C3 && !FREEINK_BAND_ONLY
    .lend_framebuffer = true,
#else
    .lend_framebuffer = false,
#endif
    .snapshot =
        [](XpSleepSnapshot* out) {
          if (!sleepBook) return false;
          *out = {syncSpan(sleepBook->path), syncPosition(sleepBook->position), KOREADER_STORE.supportsRichProgress(),
                  KOREADER_STORE.getSendMetadata(), KOREADER_STORE.supportsExtendedMetadata()};
          return true;
        },
    .write =
        [](XpSyncSpan xpath, float percentage, const XpSyncRich* rich, const XpSyncSpan* filename, XpSyncSpan title,
           XpSyncSpan author) {
          auto& progress = sleepBook->progress;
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
          auto& meta = *sleepBook->progress.metadata;
          meta.isbn.assign(reinterpret_cast<const char*>(fields->isbn.data), fields->isbn.len);
          meta.asin.assign(reinterpret_cast<const char*>(fields->asin.data), fields->asin.len);
          meta.series.assign(reinterpret_cast<const char*>(fields->series.data), fields->series.len);
          if (fields->has_index) meta.seriesIndex = fields->index;
        },
    .sidecar = [](const char* path,
                  size_t cap) { Storage.readBoundedFile("SYNC", path, cap, sleepBook->progress.metadata->extraJson); },
    .failed =
        [] {
          LOG_ERR("SYNC", "Sync on sleep: could not load the book");
          syncEngine::cancelSleepSync();
        },
};

namespace {
struct Upload {
#if CONFIG_IDF_TARGET_ESP32C3
  RenderLock lock;
#endif
  SleepBook book = std::move(*sleepBook);
  std::string hash;
  KOReaderProgress remote{};
};
}  // namespace

bool syncEngine::syncOnSleep(XpSleepUpload& upload) {
  if (!sleepBook) return false;
  static_assert(sizeof(Upload) <= sizeof(upload.storage) && alignof(Upload) <= alignof(XpSleepUpload));
  auto& state = *new (upload.storage) Upload;
  sleepBook.reset();
  auto& book = state.book;
  if (KOREADER_STORE.hasCredentials() && SyncRequest::account() == book.account) {
    state.hash = KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::FILENAME
                     ? KOReaderDocumentId::calculateFromFilename(book.path)
                     : KOReaderDocumentId::calculate(book.path);
  }
  if (state.hash.empty()) {
    state.~Upload();
    return false;
  }
  upload.clipped = !KOREADER_STORE.getSyncClippings() || clippingSync::run(book.path, state.hash);
  upload.get = {syncSpan(book.path), syncSpan(state.hash), &state.hash, &state.remote};
  upload.account = syncSpan(book.account);
  upload.local = &book.progress;
  return true;
}

void syncEngine::releaseSleepUpload(XpSleepUpload& upload) {
  std::launder(reinterpret_cast<Upload*>(upload.storage))->~Upload();
}
