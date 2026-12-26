#include "clipping_store/reader_fixture.h"
#include "clipping_store/reader_storage.h"
#include "owner_tables.h"
#include "reader_lifecycle/read_folder_session_fixture.h"
static void* clippingReader;
#include <atomic>
static std::atomic<unsigned> clippingRenderDepth{0};
#include <ArduinoJson.h>
#include <xp_clippings.h>
#if FREEINK_DEVICE_X3
#include <BoardConfig.h>
#endif
#include <ClippingStore.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <KOReaderCredentialStore.h>
#include <SecureHttpClient.h>
#include <strings.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <optional>
#include <string>
#include <vector>

#include "BuildScratch.h"
#include "clippings/ClippingSync.h"
#include "outer_lock.h"

namespace {
bool syncInProgress = false;
constexpr const char* book = "/book.epub";
std::vector<uint8_t> framebuffer(52272);

XpAppText wireSpan(const std::string& wire) { return {reinterpret_cast<const uint8_t*>(wire.data()), wire.size()}; }

void jsonTransportOracle() {
  for (bool upload : {true, false}) {
    const char* key = upload ? "accepted" : "sync_version";
    for (const auto& value :
         std::vector<std::string>{"null", "false", "true", "{}", "[]", "1", "2", "1.999999999", "1.999999", "2.5", "-1",
                                  "2e0", R"("+2")", R"("2e")", R"("2\u0000trailing")", R"("1.5")", R"("01")",
                                  R"("\u0032")", "\"" + std::string(300, '0') + "2\""}) {
      std::string wire = std::string("{\"") + key + "\":0,\"" + key + "\":" + value + "}";
      JsonDocument oracle;
      assert(!deserializeJson(oracle, wire));
      const bool matches = upload ? oracle[key].as<int>() == 1 : oracle[key].as<unsigned>() == 2;
      assert(xp_clipping_json_ack(wireSpan(wire), upload) == matches);
    }
  }
  std::string page = R"({"more":true,"more":false,"unknown":{"a":[1]},"items":[],"cursor":18446744073709551615})";
  uint64_t cursor = 3;
  bool more = true;
  for (size_t i = 0; i < page.size(); ++i) {
    assert(!xp_clipping_json_page(wireSpan(page.substr(0, i)), &cursor, &more));
    assert(cursor == 3 && more);
  }
  assert(!xp_clipping_json_page(wireSpan(page + "!"), &cursor, &more));
  assert(xp_clipping_json_page(wireSpan(page), &cursor, &more));
  assert(cursor == UINT64_MAX && !more);
  XpClippingRecord row{};
  row.start_offset = row.end_offset = UINT32_MAX;
  row.paragraph = UINT16_MAX;
  row.page_count = 1;
  std::copy_n("id", 2, row.id);
  std::vector<uint8_t> wire(32768);
  for (unsigned b = 0; b < 256; ++b) {
    std::string text{'a', char(b), 'z'};
    const size_t n = xp_clipping_json_upload(wire.data(), wire.size(), &row, wireSpan(text), false);
    JsonDocument check;
    assert(n && !deserializeJson(check, wire.data(), n));
    std::string expected = b == 0 ? "a" : b >= 128 ? "a�z" : text;
    assert(check["items"][0]["text"].as<std::string>() == expected);
    if (b && b < 32) assert(!std::memchr(wire.data(), b, n));
  }
}

void reset() {
  ClippingStoreFacade::unload();
  fake::reset();
  fake::syncHeap = 68000;
  fake::syncBufferAllocated = false;
  fake::uploads.clear();
  fake::requests = 0;
  fake::failHttpAt = -1;
  fake::incomplete = false;
  fake::remoteResponse = "{\"cursor\":0,\"more\":false,\"items\":[]}";
  syncCredentials.enabled = true;
  fake::headers.clear();
  fake::urls.clear();
  syncCredentials.serverUrl = "https://sync.test";
  syncCredentials.customHeaders.clear();
}
void released() {
  assert(!clippingRenderDepth && !syncLoanActive);
  buildscratch::lend(framebuffer.data(), framebuffer.size());
  auto* scratch = buildscratch::claim(32768);
  assert(scratch == framebuffer.data());
  buildscratch::release(scratch);
  buildscratch::reclaim();
}
bool runSync() {
  const auto takes = syncLockTakes.load();
  const auto gives = syncLockGives.load();
  bool result;
  {
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
    RenderLock outer;
    SyncFrameBufferLoan loan(framebuffer.data(), framebuffer.size());
#endif
    syncInProgress = true;
    result = clippingSync::run(book, "hash");
    syncInProgress = false;
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
    assert(!fake::syncBufferAllocated);
    assert(syncLockTakes == takes + 1 && syncLockGives == gives);
    assert(clippingRenderDepth == 1 && syncLoanActive);
#endif
  }
  assert(!clippingRenderDepth && !syncLoanActive);
  assert(syncLockTakes - takes == syncLockGives - gives);
  assert(ClippingStoreFacade::clippingCount() == 0);  // RAII unload on success and every failure.
  return result;
}
void differentTaskHolder() {
  reset();
  RenderLock outer;
  assert(syncRuntime->render_owned_by_current_task_retire_p18());
  std::promise<void> attempted;
  auto future = attempted.get_future();
  std::atomic<bool> completed{false};
  syncLockAttempt = &attempted;
  std::thread worker([&] {
    assert(!syncRuntime->render_owned_by_current_task_retire_p18());
    assert(ClippingStoreFacade::loadForBook(book, "", "", "epub"));
    ClippingStoreFacade::unload();
    completed = true;
  });
  future.wait();
  assert(!completed && clippingRenderDepth == 1);
  outer.unlock();
  worker.join();
  assert(completed && !clippingRenderDepth);
}
void add(const std::string& text, uint8_t id = 0) {
  assert(ClippingStoreFacade::loadForBook(book, "Book", "Author", "epub"));
  XpClippingRecord row{};
  row.page_count = 1;
  row.word_count = 1;
  row.end_offset = 3;
  row.id[0] = id;
  row.pending = 1;
  row.signature = 1;
  const auto wire = [](const std::string& value) -> XpAppText {
    return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
  };
  assert(xp_epub_test_clipping_insert(clippingReader, &row, wire("Chapter"), {wire(text), &text}) == 0);
  ClippingStoreFacade::unload();
}
void facadeLockContracts(bool locked) {
  reset();
  add("text");
  fake::add(book, "epub");
  std::optional<RenderLock> outer;
  if (locked) outer.emplace();
  auto mutate = [&](auto action) {
    const auto takes = syncLockTakes.load();
    const auto gives = syncLockGives.load();
    action();
    assert(syncLockTakes == takes + unsigned(!locked));
    assert(syncLockGives == gives + unsigned(!locked));
    assert(syncOwnsLock == locked);
  };
  mutate([&] { assert(ClippingStoreFacade::loadForBook(book, "", "", "epub")); });
  mutate([] { assert(ClippingStoreFacade::prepareSync()); });
  mutate([] { assert(ClippingStoreFacade::finishUploads()); });
  Clipping row;
  assert(ClippingStoreFacade::clippingAt(0, row));
  mutate([&] { assert(ClippingStoreFacade::applyRemote(row, "text", false)); });
  const auto takes = syncLockTakes.load();
  const auto gives = syncLockGives.load();
  assert(ClippingStoreFacade::clippingCount() == 1);
  std::string text;
  assert(ClippingStoreFacade::readClippingText(0, text) && text == "text");
  uint32_t offset = 0;
  char id[65]{};
  assert(ClippingStoreFacade::nextDeletion(offset, id) && !id[0]);
  assert(ClippingStoreFacade::finishDeletions());
  assert(syncLockTakes == takes && syncLockGives == gives);
  mutate([] { ClippingStoreFacade::unload(); });
  const auto beforeMove = syncLockTakes.load();
  const auto beforeGive = syncLockGives.load();
  assert(ClippingStoreFacade::moveBook(book, "/renamed.epub"));
  assert(ClippingStoreFacade::deleteForFilePath("/renamed.epub", "epub"));
  assert(syncLockTakes == beforeMove && syncLockGives == beforeGive);
  assert(syncOwnsLock == locked);
}
void maximumTextRoundTrip() {
  reset();
#if defined(CONFIG_IDF_TARGET_ESP32S3) && CONFIG_IDF_TARGET_ESP32S3
  fake::syncHeap = 100000;
#endif
  const std::string text(CLIPPING_TEXT_MAX, '\t');
  add(text);
  JsonDocument response;
  response["cursor"] = 1;
  response["more"] = false;
  auto remote = response["items"].to<JsonArray>().add<JsonObject>();
  remote["id"] = "remote";
  remote["deleted"] = 0;
  remote["revision"] = 1;
  for (auto key : {"spine", "start_page", "end_page", "pages", "start_word", "end_word", "words", "created_at",
                   "layout_signature"})
    remote[key] = 1;
  std::string escapedText = "\"";
  for (size_t i = 0; i < CLIPPING_TEXT_MAX; ++i) escapedText += "\\u0009";
  escapedText += '"';
  remote["text"] = serialized(escapedText);
  fake::remoteResponse.clear();
  serializeJson(response, fake::remoteResponse);
  assert(fake::remoteResponse.size() > 24 * 1024);
  assert(runSync());
  released();
  assert(fake::uploads.size() == 1);
  assert(fake::uploads.front().size() > 8 * 1024);
  JsonDocument upload;
  assert(!deserializeJson(upload, fake::uploads.front()));
  assert(upload["items"][0]["text"].as<std::string>() == text);
  assert(ClippingStoreFacade::loadForBook(book, "", "", "epub"));
  assert(ClippingStoreFacade::clippingCount() == 2);
  std::string stored;
  assert(ClippingStoreFacade::readClippingText(1, stored));
  assert(stored == text);
  ClippingStoreFacade::unload();
}

void probeBeforeUpload() {
  reset();
  fake::syncHeap = 100000;
  syncCredentials.serverUrl = "sync.test:9000///";
  const std::string url = "http://sync.test:9000/api/v1/clippings/hash";
  assert(runSync());
  assert(fake::urls ==
         std::vector<std::string>({url + "?cursor=0&limit=1&format=reader", url + "?limit=1&format=reader&cursor=0"}));
  fake::urls.clear();
  add("pending", 'a');
  syncCredentials.enabled = false;
  assert(runSync() && fake::urls.empty());
  syncCredentials.enabled = true;
  assert(runSync() && fake::uploads.size() == 1);
  assert(fake::urls == std::vector<std::string>(
                           {url + "?cursor=0&limit=1&format=reader", url, url + "?limit=1&format=reader&cursor=0"}));
}

// A failed batch is replayed from its first row, even if a prefix was accepted.
// Deletions commit before uploads. Uploads commit before the first page fetch.
void retryPending() {
  std::vector<std::string> expected;
  for (int failure = -1; failure < 6; ++failure) {
    reset();
    fake::syncHeap = 100000;
    add("first", 'a');
    add("second", 'b');
    add("third", 'c');
    add("fourth", 'd');
    assert(ClippingStoreFacade::loadForBook(book, "", "", "epub"));
    assert(xp_epub_test_clipping_remove(clippingReader, 3));
    assert(xp_epub_test_clipping_remove(clippingReader, 2));
    ClippingStoreFacade::unload();

    fake::failHttpAt = failure;
    assert(runSync() == (failure < 0));
    released();
    if (failure < 0) {
      expected = fake::uploads;
      assert(fake::requests == 6 && expected.size() == 4);
      assert(expected[0] == R"({"items":[{"id":"d","deleted":1}]})");
      assert(expected[1] == R"({"items":[{"id":"c","deleted":1}]})");
      assert(expected[2].find(R"("text":"first")") != std::string::npos);
      assert(expected[3].find(R"("text":"second")") != std::string::npos);
    } else {
      assert(fake::requests == failure + 1);
      assert(fake::uploads == std::vector<std::string>(expected.begin(), expected.begin() + std::max(0, failure - 1)));
    }

    fake::uploads.clear();
    fake::requests = 0;
    fake::failHttpAt = -1;
    const auto firstPending = failure < 0 || failure == 5 ? 4 : failure >= 3 ? 2 : 0;
    assert(runSync());
    released();
    assert(fake::uploads == std::vector<std::string>(expected.begin() + firstPending, expected.end()));
    assert(fake::requests == 6 - firstPending);
  }
}

bool hasHeader(const fake::Headers& headers, const std::string& name, const std::string& value) {
  return std::find(headers.begin(), headers.end(), std::make_pair(name, value)) != headers.end();
}
// Every clipping request sends one Authorization header: the configured one, else the Basic auth of progress sync.
void everyRequestSendsAuthHeaders(const SyncCredentials::Header& custom, const std::string& authorization) {
  reset();
  syncCredentials.customHeaders = {custom};
#if defined(CONFIG_IDF_TARGET_ESP32S3) && CONFIG_IDF_TARGET_ESP32S3
  fake::syncHeap = 100000;
#endif
  // The fixture random source otherwise gives both rows the same identity.
  add("kept", '1');
  add("removed", '2');
  assert(runSync());  // Probe, two uploads, pull.
  released();
  assert(ClippingStoreFacade::loadForBook(book, "", "", "epub"));
  assert(xp_epub_test_clipping_remove(clippingReader, 1));
  ClippingStoreFacade::unload();
  fake::uploads.clear();
  assert(runSync());  // Probe, delete, pull.
  released();
  assert(fake::uploads.size() == 1);
  assert(fake::uploads.front().find("\"deleted\":1") != std::string::npos);
  assert(fake::requests == 7 && fake::headers.size() == 7);
  for (const auto& headers : fake::headers) {
    assert(hasHeader(headers, "x-auth-user", "reader"));
    assert(hasHeader(headers, "x-auth-key", "key"));
    if (!custom.name.empty()) assert(hasHeader(headers, custom.name, custom.value));
    std::vector<std::string> values;
    for (const auto& [name, value] : headers) {
      if (strcasecmp(name.c_str(), "Authorization") == 0) values.push_back(value);
    }
    assert(values == std::vector<std::string>{authorization});
  }
}
}  // namespace

int main() {
  jsonTransportOracle();
  auto leaves = retirement_fixture::leavesDefaults();
  auto runtime = retirement_fixture::modelRuntime();
  auto resources = retirement_fixture::resourcesDefaults();
  runtime.render_lock = syncTake;
  runtime.render_owned_by_current_task_retire_p18 = []() -> uint8_t { return syncOwnsLock; };
  runtime.render_unlock = syncGive;
  leaves.log_enabled = [](uint8_t) -> uint8_t { return 0; };
  leaves.recents_update_path = [](XpAppText, XpAppText, XpAppText, XpAppText) {};
  leaves.state_open_path = []() -> XpAppText { return {}; };
  clipping_fixture::StorageAdapter storage(leaves, resources);
  storage.quietLog = true;
#ifdef XP_NOTES_WIRE
  static const auto write = leaves.file_write;
  leaves.file_write = [](void* file, const uint8_t* bytes, uint32_t count) -> uint32_t {
    const auto& name = clipping_fixture::StorageAdapter::file(file).path;
    const auto written = write(file, bytes, count);
    std::printf("%zu:%s:%u:%u:", name.size(), name.c_str(), count, written);
    std::fwrite(bytes, 1, count, stdout);
    return written;
  };
#endif
  resources.path_exists = [](XpAppText name) -> uint8_t {
    clipping_fixture::StorageAdapter::check();
    return ClippingTestStorage::getInstance().exists(clipping_fixture::StorageAdapter::text(name).c_str());
  };
  leaves.path_rename = [](XpAppText from, XpAppText to) -> uint8_t {
    clipping_fixture::StorageAdapter::check();
    return ClippingTestStorage::getInstance().rename(clipping_fixture::StorageAdapter::text(from).c_str(),
                                                     clipping_fixture::StorageAdapter::text(to).c_str());
  };
  storage.io = [] {
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
    if (syncInProgress) assert(syncOwnsLock && clippingRenderDepth == 1 && syncLoanActive);
#endif
  };
  fake::onRequest = [] {
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
    assert(syncOwnsLock && clippingRenderDepth == 1 && syncLoanActive);
#endif
  };
  XpAppLegacy legacy{};
  XpAppPlatform platform{&legacy, &resources, &runtime, &leaves};
  XpAppCompatibility compatibility{};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  clippingReader = xp_epub_test_read_folder_create(&leaves, &runtime, &resources);
  assert(clippingReader);

  syncRuntime = &runtime;
#ifdef XP_NOTES_WIRE
  reset();
  add("a damaged clipping", 'd');
  for (const auto& [path, file] : fake::files) {
    if (!path.ends_with(".bin")) continue;
    assert(!file->bytes.empty());
    file->bytes.pop_back();
    const auto before = file->bytes;
    assert(!runSync() && file->bytes == before);
    break;
  }
  for (bool custom : {false, true}) {
    reset();
    fake::syncHeap = 100000;
    syncCredentials.serverUrl = std::string("127.0.0.1:") + getenv("NOTES_PORT") + "///";
    if (custom) syncCredentials.customHeaders = {{"aUThorization", "fixture"}, {"", "skip"}};
    add(std::string(4096, '\t'), 'a');
    add(std::string("non-utf8\xff"), 'b');
    assert(!runSync());
    assert(runSync());
    released();
  }
#endif
  facadeLockContracts(false);
  facadeLockContracts(true);
  differentTaskHolder();
  maximumTextRoundTrip();
  probeBeforeUpload();
  retryPending();
  const std::string basic = "Basic cmVhZGVyOnBhc3M=";
  everyRequestSendsAuthHeaders({}, basic);
  everyRequestSendsAuthHeaders({"CF-Access-Client-Id", "client"}, basic);
  for (const char* name : {"Authorization", "authorization", "AuThOrIzAtIoN"}) {
    everyRequestSendsAuthHeaders({name, "Bearer fixture"}, "Bearer fixture");
  }
  for (int failure = 0; failure < 4; ++failure) {
    reset();
#if defined(CONFIG_IDF_TARGET_ESP32S3) && CONFIG_IDF_TARGET_ESP32S3
    fake::syncHeap = 100000;
#endif
    if (failure == 0) fake::failHttpAt = 0;
    if (failure == 1) fake::incomplete = true;
    if (failure == 2) fake::remoteResponse.assign(32768, 'x');
    if (failure == 3) {
      add("upload must fail");
      fake::failHttpAt = 1;
    }
    assert(!runSync());
    released();
  }
  reset();
  fake::failAlloc = 0;
  assert(!runSync());
  released();
#if defined(CONFIG_IDF_TARGET_ESP32S3) && CONFIG_IDF_TARGET_ESP32S3
  reset();
  assert(!runSync());  // Preserve the S3 heap guard.
#endif
  buildscratch::reclaim();
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
  reset();
  {
    RenderLock outer;
    assert(!clippingSync::run(book, "hash"));  // Missing loan must fail safely.
    assert(clippingRenderDepth == 1);
  }
  assert(fake::requests == 0);
#endif
#if FREEINK_DEVICE_X3
  BoardConfig::ACTIVE.displayController = BoardConfig::DisplayController::UC8253;
  for (int scenario = 0; scenario < 3; ++scenario) {
    reset();
    add("pending edit");
    fake::syncHeap = scenario == 2 ? 68000 : 100000;
    if (scenario == 1) fake::failAlloc = 0;
    if (scenario != 0) {
      assert(!runSync());
      assert(fake::requests == 0);
      fake::syncHeap = 100000;
    }
    assert(runSync());
    assert(fake::uploads.size() == 1);
    released();
  }
  reset();
  add("retry this edit");
  fake::failAlloc = 0;
  {
    RenderLock outer;
    SyncFrameBufferLoan shortLoan(framebuffer.data(), 1);
    assert(!clippingSync::run(book, "hash"));
  }
  assert(fake::requests == 0);
  fake::syncHeap = 100000;
  assert(runSync());
  assert(fake::uploads.size() == 1 && fake::uploads[0].find("retry this edit") != std::string::npos);
#endif
  xp_epub_test_read_folder_destroy(clippingReader);
  assert(storage.files.empty() && !clippingRenderDepth && !retirement_fixture::modelDepth);
  std::puts("Clipping sync tests passed through the real App store and native facade");
}
