#include <ArduinoJson.h>
#include <HalClock.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <KOReaderDocumentId.h>
#include <KOReaderSyncClient.h>
#include <SecureHttpClient.h>
#include <SyncBridge.h>
#include <TrustedTime.h>
#include <activities/RenderLock.h>
#include <xp_sleep_sync.h>

#include <cassert>
#include <cstdio>
#include <string>
#include <tuple>
#include <vector>

#include "../../lib/KOReaderSync/KOReaderAccount.h"
#include "sync/BookmarkSync.h"
#include "sync/ReadingSessionLog.h"
#include "sync/SyncEngine.h"
#include "sync/SyncRequest.h"
#include "util/BookmarkUtil.h"

extern "C" bool xp_test_sync_sessions();
extern "C" bool xp_test_sync_bookmarks(XpSyncSpan, XpSyncSpan);
extern "C" uint32_t xp_test_sync_pull(const XpSyncLoan*, bool);
extern "C" void xp_test_sync_upload(XpSyncSpan path, XpSyncSpan moved, bool (*start)(XpSleepUpload*),
                                    XpSyncSpan (*digest)(XpSyncSpan, bool), void (*release)(XpSleepUpload*));

std::vector<std::string> progressFetches;
bool primaryProgressMissing = false;
int pushes = 0;
bool failPull = false;
bool switchDuringPull = false;
bool rotateDuringPull = false;
float serverPosition = 0;
int fake::progress(const std::string& url, std::string& out) {
  assert(url == "https://sync.test/syncs/progress/filename-id?position_kinds=locator,percentage");
  progressFetches.push_back("filename-id");
  if (failPull) return -1;
  if (rotateDuringPull) syncCredentials.password.append(1, 'x');
  if (switchDuringPull) syncCredentials.account = "changed";
  if (primaryProgressMissing) return 404;
  out = R"({"progress":"/primary","percentage":)" + std::to_string(serverPosition) + "}";
  return 200;
}
int fake::push(const std::string& body) {
  assert(RenderLock::held && body.find(R"("document":"filename-id")") != std::string::npos);
  ++pushes;
  return 200;
}
std::string KOReaderDocumentId::calculate(const std::string&) { return "binary-id"; }
std::string KOReaderDocumentId::calculateFromFilename(const std::string&) { return "filename-id"; }

extern "C" int64_t xp_test_history_clock(bool*);
extern "C" bool xp_test_history_append(XpAppText, XpAppText, XpAppText, int64_t, bool, uint32_t, uint16_t, uint16_t);
int64_t readingSessionLog::clockNow(bool* chip) { return xp_test_history_clock(chip); }
bool readingSessionLog::append(const std::string& doc, const std::string& path, const std::string& title, int64_t start,
                               bool chip, uint32_t seconds, uint16_t from, uint16_t to) {
  return xp_test_history_append(syncText(doc), syncText(path), syncText(title), start, chip, seconds, from, to);
}

namespace legacy {
bool append(const std::string&, const std::string&, const std::string&, int64_t, bool, uint32_t, uint16_t, uint16_t);
}
namespace {
constexpr const char* book = "/book.epub";
const std::string document(32, 'a');
std::vector<std::string> uploads;

size_t acceptedCount(const std::string& body) {
  JsonDocument doc;
  assert(!deserializeJson(doc, body));
  return doc["items"].size();
}

void compareHistory() {
  constexpr auto log = "/.crosspoint/reading_sessions.jsonl";
  for (size_t n : {0u, 1u, 79u, 80u, 81u, 256u, 512u, 900u}) {
    for (int fault = 0; fault < 6; fault++) {
      const auto trial = [&](auto append) {
        fake::reset();
        fake::add(log, fault == 0 ? "complete\n" : "partial");
        if (fault == 2) fake::failOpen = 0;
        if (fault == 3) fake::failRead = 0;
        if (fault == 4) fake::shortWrite = 7;
        if (fault == 5) fake::failWrite = 0;
        const auto ok =
            append(document, std::string(n, 'p'), std::string(n, 'q') + "한글", 1700000000, n % 2, 60, 1, 9999);
        const auto& bytes = fake::files.at(log)->bytes;
        return std::tuple(ok, std::string(bytes.begin(), bytes.end()), fake::writesByPath[log]);
      };
      const auto original = trial(legacy::append);
      const auto candidate = trial(readingSessionLog::append);
      assert(original == candidate);
      assert(std::get<0>(candidate) == (fault < 2));
      if (fault >= 2) assert(std::get<1>(candidate) == "partial");
    }
  }
  fake::reset();
}
void sessionsUploadOnce() {
  fake::reset();
  uploads.clear();
  bool acknowledge = false;
  fake::server = [&](const std::string& method, const std::string& url, const std::string& body) -> std::string {
    assert(method == "PUT" && url == "https://sync.test/api/v1/stats/sessions");
    uploads.push_back(body);
    if (!acknowledge) return "{\"until\":1}";
    JsonDocument request;
    deserializeJson(request, body);
    JsonDocument response;
    for (JsonObjectConst item : request["items"].as<JsonArrayConst>()) {
      response["accepted_session_ids"].add(item["session_id"].as<std::string>());
    }
    std::string json;
    serializeJson(response, json);
    return json;
  };

  assert(!readingSessionLog::append("not-a-document", book, "Title", 1700000000, false, 60, 0, 10));
  assert(readingSessionLog::append(document, book, "A \"quoted\" title", 1700000000, false, 600, 100, 250));
  assert(readingSessionLog::append(document, book, "A \"quoted\" title", fake::now + 3600, false, 600, 250,
                                   300));  // wrong clock: kept, not uploaded
  for (int i = 1; i <= 21; ++i)
    assert(readingSessionLog::append(document, book, "A \"quoted\" title", 1700000000 + i * 1000, false, 30, 0, 0));

  // Path and title are stored escaped, and a path too long for one line is left out.
  const auto& log = fake::files["/.crosspoint/reading_sessions.jsonl"]->bytes;
  const std::string stored(log.begin(), log.end());
  assert(stored.find("\"title\":\"A \\\"quoted\\\" title\",\"path\":\"/book.epub\"}\n") != std::string::npos);
  assert(readingSessionLog::append(document, std::string(600, 'p'), "Long", 1700050000, false, 30, 0, 0));
  const std::string grown(log.begin(), log.end());
  assert(grown.find("\"title\":\"Long\"}\n") != std::string::npos && grown.find("ppp") == std::string::npos);

  // A server that does not list the stored ids leaves everything queued.
  assert(!xp_test_sync_sessions());
  assert(uploads.size() == 1);

  uploads.clear();
  acknowledge = true;
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 2);
  JsonDocument first;
  deserializeJson(first, uploads[0]);
  assert(first["device_id"] == "crosspoint-reader" && first["items"].size() == 20);
  // Every request carries the reader's clock so the server can correct a clock that runs ahead.
  assert(first["device_time"] == fake::now);
  JsonDocument second;
  deserializeJson(second, uploads[1]);
  assert(second["device_time"] == fake::now);
  assert(first["items"][0]["session_id"] == "1700000000-a0a1a2a3a4a5");
  assert(first["items"][0]["document"] == document);
  assert(uploads[0].find("title") == std::string::npos && uploads[0].find("/book.epub") == std::string::npos);
  assert(first["items"][0]["started_at"] == 1700000000 && first["items"][0]["ended_at"] == 1700000600);
  assert(first["items"][0]["seconds"] == 600 && first["items"][0]["utc_offset_minutes"].is<int>());
  assert(acceptedCount(uploads[1]) == 3);

  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.empty());

  // Only sessions added since the last upload are sent.
  assert(readingSessionLog::append(document, book, "A \"quoted\" title", 1700100000, false, 45, 0, 0));
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);

  // A power cut left an unfinished line. The next session starts on its own line and is uploaded.
  auto& bytes = fake::files["/.crosspoint/reading_sessions.jsonl"]->bytes;
  const char cut[] = "{\"doc\":\"";
  bytes.insert(bytes.end(), cut, cut + sizeof(cut) - 1);
  assert(readingSessionLog::append(document, book, "After the cut", 1700200000, false, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);

  // An unfinished last line is not uploaded, and the upload position stays in front of it.
  bytes.insert(bytes.end(), cut, cut + sizeof(cut) - 1);
  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.empty());
  assert(readingSessionLog::append(document, book, "After the cut", 1700300000, false, 45, 0, 0));
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);

  // A clock that was never set sends no reading of it.
  const int64_t savedNow = fake::now;
  fake::now = 0;
  assert(readingSessionLog::append(document, book, "Unset clock", 1700400000, false, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  fake::now = savedNow;
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);
  JsonDocument unset;
  assert(!deserializeJson(unset, uploads[0]) && !unset["device_time"].is<int64_t>());

  // Without a clock chip, sessions follow the trusted clock.
  assert(readingSessionLog::clockNow() == fake::now);
  // A chip holding a plausible date wins, as on the status bar; one that was never set does not.
  fake::chipNow = 1000;
  assert(readingSessionLog::clockNow() == fake::now);
  const int64_t chip = fake::now - 7200;  // trusted clock two hours ahead of the chip
  fake::chipNow = chip;
  assert(readingSessionLog::clockNow() == chip);
  // A session stamped while the trusted clock ran ahead still uploads, with the chip as device_time.
  assert(readingSessionLog::append(document, book, "Chip clock", fake::now - 600, true, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  fake::chipNow = 0;
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);
  JsonDocument chipped;
  assert(!deserializeJson(chipped, uploads[0]) && chipped["device_time"] == chip);
  const auto& marked = fake::files["/.crosspoint/reading_sessions.jsonl"]->bytes;
  assert(
      std::string(marked.begin(), marked.end()).find("\"title\":\"Chip clock\",\"path\":\"/book.epub\",\"clk\":1}") !=
      std::string::npos);

  // A chip ahead of a lagging trusted clock: its sessions are not taken for future ones.
  fake::chipNow = fake::now + 3600;
  assert(readingSessionLog::append(document, book, "Chip ahead", fake::now + 1800, true, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);
  JsonDocument ahead;
  assert(!deserializeJson(ahead, uploads[0]) && ahead["device_time"] == fake::now + 3600);

  // The mark follows the clock the start came from, not the chip's state when the session is saved.
  fake::chipNow = 0;
  assert(readingSessionLog::append(document, book, "Chip start", 1700450000, true, 45, 0, 0));
  const auto& carried = fake::files["/.crosspoint/reading_sessions.jsonl"]->bytes;
  assert(
      std::string(carried.begin(), carried.end()).find("\"title\":\"Chip start\",\"path\":\"/book.epub\",\"clk\":1}") !=
      std::string::npos);
  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.size() == 1 && acceptedCount(uploads[0]) == 1);
  JsonDocument unread;
  assert(!deserializeJson(unread, uploads[0]) && !unread["device_time"].is<int64_t>());

  // A chip session ahead of the trusted clock waits while the chip can't be read, with
  // everything behind it, and goes once the chip answers again.
  assert(readingSessionLog::append(document, book, "Chip waits", fake::now + 1800, true, 45, 0, 0));
  assert(readingSessionLog::append(document, book, "Behind it", 1700460000, false, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  assert(uploads.empty());
  fake::chipNow = fake::now + 3600;
  assert(xp_test_sync_sessions());
  fake::chipNow = 0;
  assert(uploads.size() == 2 && acceptedCount(uploads[0]) == 1 && acceptedCount(uploads[1]) == 1);

  // Sessions from the two clocks go in separate batches, each with its own clock's reading.
  fake::chipNow = 0;
  assert(readingSessionLog::append(document, book, "Trusted clock", 1700500000, false, 45, 0, 0));
  fake::chipNow = chip;
  assert(readingSessionLog::append(document, book, "Chip clock", 1700600000, true, 45, 0, 0));
  uploads.clear();
  assert(xp_test_sync_sessions());
  fake::chipNow = 0;
  assert(uploads.size() == 2 && acceptedCount(uploads[0]) == 1 && acceptedCount(uploads[1]) == 1);
  JsonDocument trustedBatch;
  JsonDocument chipBatch;
  assert(!deserializeJson(trustedBatch, uploads[0]) && trustedBatch["device_time"] == fake::now);
  assert(!deserializeJson(chipBatch, uploads[1]) && chipBatch["device_time"] == chip);
  assert(trustedBatch["items"][0]["started_at"] == 1700500000 && chipBatch["items"][0]["started_at"] == 1700600000);
}

void historyAccountReplay() {
  fake::reset();
  constexpr char log[] = "/.crosspoint/reading_sessions.jsonl";
  constexpr char state[] = "/.crosspoint/reading_sessions_sync.json";
  assert(readingSessionLog::append(document, book, "title", 1700000000, false, 60, 0, 100));
  // A newer journal can add fields. Replay only the familiar projection,
  // leaving the new metadata untouched for a later firmware.
  auto& journal = fake::files[log]->bytes;
  const std::string future = R"("version":2,"new_field":"local-only",)";
  journal.insert(journal.begin() + 1, future.begin(), future.end());
  const auto original = journal;
  int puts = 0;
  fake::server = [&](const auto&, const auto&, const auto& body) -> std::string {
    assert(body.find("local-only") == std::string::npos);
    ++puts;
    if (puts == 1) return "{}";
    return R"({"accepted_session_ids":["1700000000-a0a1a2a3a4a5"]})";
  };
  assert(!xp_test_sync_sessions());
  fake::shortWrite = 0;
  assert(!xp_test_sync_sessions());
  assert(!Storage.exists(state));
  for (const char* user : {"first", "second", "first"}) {
    syncCredentials.account = user;
    assert(xp_test_sync_sessions());
    assert(xp_test_sync_sessions());
    assert(fake::files[log]->bytes == original);
  }
  assert(puts == 5);
  for (const char* invalid : {"{", R"({"version":2,"account":"a","offset":4})"}) {
    fake::add(state, invalid);
    const auto old = fake::files[state]->bytes;
    assert(!xp_test_sync_sessions());
    assert(fake::files[state]->bytes == old && fake::files[log]->bytes == original);
  }
}
}  // namespace
namespace {
constexpr char bookmarkPath[] = "/.crosspoint/bookmarks/book.json";
std::string contents(const char* path) {
  const auto& data = fake::files.at(path)->bytes;
  return {data.begin(), data.end()};
}
extern "C" bool xp_bookmark_edit(const BookmarkPorts*, XpAppText, XpAppText);
void bookmarkEdits() {
  std::string result;
  const BookmarkPorts ports{&result, [](void* ctx, XpAppText data) {
                              static_cast<std::string*>(ctx)->assign(reinterpret_cast<const char*>(data.data),
                                                                     data.len);
                              return true;
                            }};
  const std::string before =
      R"({"bookmarks":[{"xpath":"/a","name":"one","sy":true},{"xpath":"/b","sy":true},{"xpath":"/c","sy":true}],"acct":"A"})";
  const std::string edited = R"({"bookmarks":[{"xpath":"/a","name":"two"},{"xpath":"/c"}]})";
  assert(xp_bookmark_edit(&ports, syncText(before), syncText(edited)));
  JsonDocument saved;
  assert(!deserializeJson(saved, result));
  assert(saved["acct"] == "A" && saved["del"].size() == 1);
  assert(saved["bookmarks"][0]["sy"].isNull() && saved["bookmarks"][1]["sy"] == true);
  const auto savedOnce = result;
  assert(xp_bookmark_edit(&ports, syncText(savedOnce), syncText(edited)) && savedOnce == result);
  for (const auto& broken : std::vector<std::string>{"{", R"({"bookmarks":[],"version":2})"}) {
    assert(!xp_bookmark_edit(&ports, syncText(broken), syncText(edited)));
    assert(result == savedOnce);
  }
}
void bookmarkDeletionAfterAccountSwitch() {
  fake::reset();
  syncCredentials.account = "alpha";
  const std::string oldAccount = SyncRequest::account() + "#" + document;
  const std::string original =
      R"({"bookmarks":[{"xpath":"/chapter","percentage":0.5,"sy":true},)"
      R"({"xpath":"/keep","percentage":0.75,"summary":"summary","name":"local","si":2,"pc":9,"pp":3,"vo":77,"sy":true}],)"
      R"("acct":")" +
      oldAccount + R"(","del":["0000000000000000"]})";
  syncCredentials.account = "beta";
  fake::add(bookmarkPath, original);
  fake::add("/cache/progress.bin", "123456");
  fake::add("/clippings", "keep");
  int puts = 0;
  bool interrupted = false;
  std::string id;
  fake::server = [&](const std::string& method, const auto&, const std::string& body) -> std::string {
    if (method == "PUT") {
      ++puts;
      JsonDocument doc;
      assert(!deserializeJson(doc, body));
      // Re-upload the local rows to the new account. Drop the old account's queued deletion.
      assert(doc["items"].size() == 2);
      assert(doc["items"][0]["xpath"] == "/chapter" && doc["items"][1]["xpath"] == "/keep");
      id = doc["items"][0]["id"].as<std::string>();
      assert(id.size() == 16);
      return R"({"accepted":2})";
    }
    if (interrupted) return {};
    return R"({"cursor":1,"more":false,"items":[{"deleted":1,"id":")" + id + R"("}]})";
  };
  // Restart after the old file moved to .bak but before publication.
  const auto backup = std::string(bookmarkPath) + ".bak";
  fake::files[backup] = fake::files.at(bookmarkPath);
  fake::files.erase(bookmarkPath);
  fake::add(std::string(bookmarkPath) + ".tmp", "{");
  interrupted = true;
  assert(!xp_test_sync_bookmarks(syncSpan(book), syncSpan(document)));
  assert(contents(backup.c_str()) == original);
  fake::files[bookmarkPath] = fake::files.at(backup);
  fake::files.erase(backup);
  assert(!xp_test_sync_bookmarks(syncSpan(book), syncSpan(document)));
  assert(contents(bookmarkPath) == original);
  interrupted = false;
  fake::shortWrite = 0;
  assert(!xp_test_sync_bookmarks(syncSpan(book), syncSpan(document)));
  assert(contents(bookmarkPath) == original);
  assert(xp_test_sync_bookmarks(syncSpan(book), syncSpan(document)));
  assert(puts == 4);
  // As in upstream, the server can delete a matching ID in the same run as the upload.
  JsonDocument saved;
  assert(!deserializeJson(saved, contents(bookmarkPath)));
  assert(saved["acct"] == SyncRequest::account() + "#" + document);
  assert(saved["del"].isNull() && saved["bookmarks"].size() == 1);
  const JsonObjectConst kept = saved["bookmarks"][0].as<JsonObjectConst>();
  assert(kept["xpath"] == "/keep" && kept["percentage"] == 0.75);
  assert(kept["summary"] == "summary" && kept["name"] == "local");
  assert(kept["si"] == 2 && kept["pc"] == 9 && kept["pp"] == 3 && kept["vo"] == 77 && kept["sy"] == true);
  for (const auto& bad : std::vector<std::string>{"{", R"({"bookmarks":[],"version":2})", std::string(50001, ' ')}) {
    fake::add(bookmarkPath, bad);
    assert(!xp_test_sync_bookmarks(syncSpan(book), syncSpan(document)));
    assert(contents(bookmarkPath) == bad);
  }
  assert(contents("/cache/progress.bin") == "123456" && contents("/clippings") == "keep");
}
}  // namespace

// No clipping store is installed in this fixture. Loading fails before HTTP.
static bool clipping;
extern "C" const XpClippingTransport* xp_test_clipping_open(void*, XpAppText hash) {
  assert(RenderLock::held && !clipping &&
         std::string_view(reinterpret_cast<const char*>(hash.data), hash.len) == "filename-id");
  clipping = true;
  static const XpClippingTransport transport{[](void*, XpAppText*) -> uint8_t* { std::abort(); },
                                             [](void*, XpAppText, bool) -> XpAppText { std::abort(); },
                                             [](void*, size_t) -> uint8_t* { std::abort(); },
                                             [](void*, size_t) -> XpAppText { std::abort(); },
                                             [](void*, uint64_t) -> XpAppText { std::abort(); },
                                             [] { std::abort(); },
                                             [](void*) { std::abort(); }};
  return &transport;
}
extern "C" void xp_test_clipping_close(void*) {
  assert(clipping && RenderLock::held);
  clipping = false;
}

void engineGatesEveryUpload() {
  fake::reset();
  fake::add(bookmarkPath, R"({"bookmarks":[{"xpath":"/local","percentage":0.25}]})");
  assert(readingSessionLog::append(document, book, "A \"quoted\" title", 1700000000, false, 600, 0, 0));
  syncCredentials.enabled = false;  // Sync Clippings off
  progressFetches.clear();

  // A server without the extensions is probed, receives nothing else, and still syncs progress.
  int requests = 0;
  fake::server = [&](const std::string& method, const std::string&, const std::string&) -> std::string {
    assert(method == "GET");
    ++requests;
    return "{\"items\":[]}";
  };
  const std::string path = book, hash = "filename-id";
  KOReaderProgress remote{};
  XpSyncLoan loan{syncSpan(path), syncSpan(hash), &hash, &remote};
  assert(xp_test_sync_pull(&loan, true) == KOReaderSyncClient::OK);
  assert(requests == 1 && remote.progress == "/primary");
  syncCredentials.serverType = KOReaderServerType::KOSYNC;
  progressFetches.clear();
  assert(xp_test_sync_pull(&loan, true) == KOReaderSyncClient::OK);
  assert(requests == 1 && progressFetches == std::vector<std::string>{"filename-id"});
  syncCredentials.serverType = KOReaderServerType::CROSSPOINT;
  progressFetches.clear();
  assert(xp_test_sync_pull(&loan, false) == KOReaderSyncClient::NETWORK_ERROR);
  assert(requests == 2 && progressFetches.empty());

  // A supporting server receives the bookmark and the session.
  uploads.clear();
  fake::server = [](const std::string& method, const std::string& url, const std::string& body) -> std::string {
    if (method == "GET") return "{\"sync_version\":2,\"cursor\":0,\"more\":false,\"items\":[]}";
    uploads.push_back(url);
    if (url.find("/stats/sessions") != std::string::npos) {
      return "{\"accepted_session_ids\":[\"1700000000-a0a1a2a3a4a5\"]}";
    }
    return "{\"accepted\":" + std::to_string(acceptedCount(body)) + "}";
  };
  assert(xp_test_sync_pull(&loan, true) == KOReaderSyncClient::OK);
  assert(uploads.size() == 2);
  assert(uploads[0].find("/api/v1/bookmarks/") != std::string::npos);
  assert(uploads[1].find("/api/v1/stats/sessions") != std::string::npos);
  syncCredentials.enabled = true;
}

void sleepIsolation() {
  fake::reset();
  fake::add("/cache/progress.bin", "123456");
  fake::add("/clippings", "keep");
  fake::add(bookmarkPath, "saved");
  syncCredentials.serverType = KOReaderServerType::KOSYNC;
  syncCredentials.account = "first";
  syncCredentials.enabled = false;
  auto attempt = [&](int expected) {
    static std::string user;
    user = syncCredentials.account;
    syncCredentials.account = "first";
    ko::xp_ko_storage()->options[3] = syncCredentials.enabled;
    xp_test_sync_upload(
        syncSpan(book), syncSpan("/read/book.epub"),
        [](XpSleepUpload* upload) {
          assert(syncEngine::sleepSyncPending() && !RenderLock::held);
          syncCredentials.account = user;
          return syncEngine::syncOnSleep(*upload);
        },
        [](XpSyncSpan path, bool filename) {
          assert(RenderLock::held && !syncEngine::sleepSyncPending());
          assert(std::string_view(reinterpret_cast<const char*>(path.data), path.len) == "/read/book.epub");
          assert(filename);
          static const std::string hash = "filename-id";
          return syncSpan(hash);
        },
        [](XpSleepUpload* upload) {
          assert(!clipping && RenderLock::held);
          syncEngine::releaseSleepUpload(*upload);
        });
    XpSleepUpload again;
    assert(!RenderLock::held && !syncEngine::sleepSyncPending() && !syncEngine::syncOnSleep(again));
    assert(pushes == expected);
    assert(contents("/cache/progress.bin") == "123456" && contents("/clippings") == "keep" &&
           contents(bookmarkPath) == "saved");
  };
  serverPosition = .8f;
  attempt(0);
  failPull = true;
  attempt(0);
  serverPosition = .2f;
  failPull = false;
  attempt(1);
  primaryProgressMissing = true;
  attempt(2);
  primaryProgressMissing = false;
  switchDuringPull = true;
  attempt(2);
  switchDuringPull = false;
  attempt(2);
  syncCredentials.account = "first";
  attempt(3);
  serverPosition = .5f;
  rotateDuringPull = true;
  const auto previousSize = syncCredentials.password.size();
  attempt(4);
  assert(syncCredentials.password.size() == previousSize + 1);
  rotateDuringPull = false;
  attempt(5);
  syncCredentials.serverType = KOReaderServerType::CROSSPOINT;
  syncCredentials.enabled = true;
  progressFetches.clear();
  int probes = 0;
  fake::server = [&](const std::string& method, const std::string&, const std::string&) -> std::string {
    assert(RenderLock::held && !clipping && method == "GET");
    ++probes;
    return "{}";
  };
  attempt(5);
  assert(probes == 1 && progressFetches.empty());
}
int main() {
  fake::syncHeap = 100000;
  engineGatesEveryUpload();
  bookmarkEdits();
  bookmarkDeletionAfterAccountSwitch();
  compareHistory();
  sessionsUploadOnce();
  historyAccountReplay();
  sleepIsolation();
}
