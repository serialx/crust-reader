#pragma once

#include <KOReaderSyncClient.h>

#include <optional>
#include <string>

struct CrossPointPosition;

// One sync of one book with the configured server.
//
// Reading progress is the standard KOSync exchange (KOReaderSyncClient) and is
// all that a plain KOSync server ever receives. Servers that offer the
// CrossPoint Sync extensions also get clippings (when enabled), bookmarks, and
// reading sessions.
namespace syncEngine {

// The document id for the configured match method; empty when the book cannot be read.
std::string documentId(const std::string& bookPath);

void syncProgressExtensions(const std::string& bookPath, const std::string& documentHash);
bool syncExtensions(const std::string& bookPath, const std::string& documentHash);

// What the server holds at the start of a sync.
struct Pull {
  std::string documentHash;      // empty: the document id could not be calculated
  bool extensionsSynced = true;  // false: Sync Clippings is enabled and failed; progress was not fetched
  KOReaderSyncClient::Error result = KOReaderSyncClient::OK;  // NOT_FOUND: the server has no progress
  KOReaderProgress remote;
  // Smart sync only: the record stored under the other match method's id, for
  // the caller to compare once both positions can be mapped into the book.
  std::optional<KOReaderProgress> alternate;
};

// Syncs the extensions, then fetches remote progress. Bookmarks and reading
// sessions are best effort; what was not sent stays queued on the SD card.
// C3 callers hold the render lock.
Pull pull(const std::string& bookPath, bool smartSync);

// Uploads the position the user or smart sync chose.
KOReaderSyncClient::Error push(const KOReaderProgress& progress);

// Sync On Sleep. The reader records its book and position before sleep starts;
// syncOnSleep() runs after the reader has closed, when its memory is free.
void noteSleepBook(const std::string& bookPath, const CrossPointPosition& position);
// The reader may move a finished book while it closes; the recorded path follows it.
void sleepBookMoved(const std::string& from, const std::string& to);
bool sleepSyncPending();
void cancelSleepSync();
void uploadSleepProgress(const std::string& path, const std::string& account, KOReaderProgress& progress);

// With WiFi connected, consume the snapshot once. C3 holds the render lock.
void syncOnSleep();

}  // namespace syncEngine
