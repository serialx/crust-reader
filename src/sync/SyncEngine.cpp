#include "SyncEngine.h"

#include <KOReaderCredentialStore.h>
#include <KOReaderDocumentId.h>
#include <Logging.h>

#include <utility>

#include "BookmarkSync.h"
#include "ReadingSessionLog.h"
#include "SyncRequest.h"
#include "clippings/ClippingSync.h"

namespace {
std::string documentIdFor(const std::string& bookPath, const DocumentMatchMethod method) {
  return method == DocumentMatchMethod::FILENAME ? KOReaderDocumentId::calculateFromFilename(bookPath)
                                                 : KOReaderDocumentId::calculate(bookPath);
}

}  // namespace

bool syncEngine::syncExtensions(const std::string& bookPath, const std::string& documentHash) {
  // Release clipping storage and transport before allocating extension scratch.
  const bool clippingsSynced = !KOREADER_STORE.getSyncClippings() || clippingSync::run(bookPath, documentHash);
  syncProgressExtensions(bookPath, documentHash);
  return clippingsSynced;
}

void syncEngine::syncProgressExtensions(const std::string& bookPath, const std::string& documentHash) {
  if (!KOREADER_STORE.hasCredentials() || KOREADER_STORE.getServerType() == KOReaderServerType::KOSYNC) return;
  SyncRequest sync;
  if (!sync.ready()) return;
  const std::string url = KOREADER_STORE.getBaseUrl() + "/api/v1/bookmarks/" + documentHash;
  if (xp_sync_offered(sync.transfer(url + "?cursor=0&limit=1"))) {
    if (!bookmarkSync::run(sync, bookPath, documentHash)) LOG_ERR("SYNC", "Bookmark sync failed");
    if (!readingSessionLog::upload(sync)) LOG_ERR("SYNC", "Reading session upload failed");
  }
}

std::string syncEngine::documentId(const std::string& bookPath) {
  return documentIdFor(bookPath, KOREADER_STORE.getMatchMethod());
}

syncEngine::Pull syncEngine::pull(const std::string& bookPath, const bool smartSync) {
  Pull pull{};
  const DocumentMatchMethod method = KOREADER_STORE.getMatchMethod();
  pull.documentHash = documentIdFor(bookPath, method);
  if (pull.documentHash.empty()) return pull;

  pull.extensionsSynced = syncExtensions(bookPath, pull.documentHash);
  if (!pull.extensionsSynced) return pull;

  pull.result = KOReaderSyncClient::getProgress(pull.documentHash, pull.remote);
  LOG_DBG("SYNC", "Remote progress: result=%d http=%d doc=%s", pull.result, KOReaderSyncClient::lastHttpCode,
          pull.documentHash.c_str());

  if (smartSync) {
    // The same book may have been synced under the other match method by another device.
    const std::string alternateHash =
        documentIdFor(bookPath, method == DocumentMatchMethod::FILENAME ? DocumentMatchMethod::BINARY
                                                                        : DocumentMatchMethod::FILENAME);
    KOReaderProgress alternate;
    if (!alternateHash.empty() && alternateHash != pull.documentHash &&
        KOReaderSyncClient::getProgress(alternateHash, alternate) == KOReaderSyncClient::OK) {
      if (pull.result == KOReaderSyncClient::NOT_FOUND) {
        pull.remote = std::move(alternate);
        pull.result = KOReaderSyncClient::OK;
      } else {
        pull.alternate = std::move(alternate);
      }
    }
  }
  return pull;
}

KOReaderSyncClient::Error syncEngine::push(const KOReaderProgress& progress) {
  return KOReaderSyncClient::updateProgress(progress);
}

void syncEngine::uploadSleepProgress(const std::string& path, const std::string& account, KOReaderProgress& progress) {
  if (!KOREADER_STORE.hasCredentials() || SyncRequest::account() != account) return;
  const Pull remote = pull(path, false);
  if (remote.documentHash.empty() || !remote.extensionsSynced || SyncRequest::account() != account) return;
  if (remote.result != KOReaderSyncClient::NOT_FOUND &&
      !(remote.result == KOReaderSyncClient::OK && progress.percentage >= remote.remote.percentage))
    return;
  progress.document = remote.documentHash;
  const auto result = push(progress);
  LOG_INF("SYNC", "Sync on sleep: progress upload result=%d", result);
}
