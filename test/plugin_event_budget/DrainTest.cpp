#include <HalStorage.h>
#include <LibraryBuilder.h>
#include <SecureHttpClient.h>
#include <gtest/gtest.h>

#include <string>
#include <string_view>
#include <vector>

#include "components/UITheme.h"
#include "network/WifiPowerSaveGuard.h"
#include "util/PluginEvents.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"

uint32_t millis() { return freeink::fakeNow; }
void sleepImageChanged(const char*) {}
namespace library {
unsigned marks = 0;
const XpLibraryIo* dirtyServices(void*, uint8_t** dirty) {
  static uint8_t fallback;
  static const XpLibraryIo io{
      nullptr,
      [](void*, uint8_t op, uint32_t, const uint8_t* path, uint8_t*, size_t, uint64_t) -> int64_t {
        if (op == 1) {
          ++marks;
          EXPECT_STREQ(reinterpret_cast<const char*>(path), "/.crosspoint/library.dirty");
          EXPECT_EQ(Storage.files.at("/book.txt"), "replacement");
          EXPECT_FALSE(Storage.exists("/book.txt.part"));
          EXPECT_FALSE(Storage.exists("/book.txt.bak"));
          EXPECT_TRUE(Storage.exists("/plugins/a/events.jsonl"));
        }
        return 1;
      },
      [](void*, uint8_t op, const uint8_t*, const uint8_t*) -> uint8_t { return op != 0; }, nullptr};
  if (!dirty) return nullptr;
  *dirty = &fallback;
  return &io;
}
}  // namespace library
namespace PluginLocations {
std::vector<Entry> entries;
std::vector<Entry> scanPlugins() { return entries; }
std::string findPluginDir(const char*) { return {}; }
}  // namespace PluginLocations

namespace {

using freeink::SecureHttpClient;

const std::string line = R"({"e":"sleep.enter","id":"stable-1","ts":1,"vars":{}})"
                         "\n";
const std::string second = R"({"e":"sleep.enter","id":"stable-2","ts":2,"vars":{}})"
                           "\n";
const std::string manifest = R"({"events":{"sleep.enter":{"request":{"url":"https://example.test/frame"}}}})";
const std::string grant =
    R"({"token":{"file":"token.json"},"auth":{"type":"password","request":{"url":"https://example.test/auth"}},"events":{"sleep.enter":{"request":{"url":"https://example.test/frame"}}}})";
const std::string download =
    R"({"events":{"sleep.enter":{"download":{"url":"https://example.test/frame","dest":"/frame.dat"}}}})";

void setup(const std::vector<std::string>& names, const std::string& deviceJson, const std::string& outbox) {
  library::marks = 0;
  httptransfer::modes.clear();
  Storage.files.clear();
  PluginLocations::entries.clear();
  freeink::fakeNow = 0;
  SecureHttpClient::sends = 0;
  SecureHttpClient::sent.clear();
  SecureHttpClient::beginDelayMs = 0;
  SecureHttpClient::aborted = false;
  for (const auto& name : names) {
    const std::string dir = "/plugins/" + name;
    PluginLocations::entries.push_back({name, dir, false, true, false});
    Storage.files[dir + "/device.json"] = deviceJson;
    Storage.files[dir + "/events.jsonl"] = outbox;
  }
  pluginevents::refreshSubscriptions();
}

TEST(PluginDrainBudget, JoinWithoutSubscribersLeavesOrphanQueueUntouched) {
  setup({}, manifest, "");
  Storage.files["/plugins/a/events.jsonl"] = line;
  pluginevents::drain(nullptr);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), line);
  EXPECT_EQ(SecureHttpClient::sends, 0u);
  EXPECT_TRUE(httptransfer::modes.empty());
}

TEST(PluginDrainBudget, JoinDeliversExactlyFourAndRemovesQueue) {
  setup({"a"}, manifest, line + second + line + second);
  SecureHttpClient::replies.assign(4, {200, "", 10000});
  pluginevents::drain(nullptr);
  EXPECT_EQ(SecureHttpClient::sends, 4u);
  EXPECT_EQ(httptransfer::modes, (std::vector<int32_t>{0, 1, 0, 1, 0, 1, 0, 1}));
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, JoinCountsMalformedButSkipsBlankAndRewritesExactSuffix) {
  const auto tail = "\n" + second + line.substr(0, line.size() - 1);
  setup({"a", "b"}, manifest, line + "\n{bad\n" + second + line + tail);
  SecureHttpClient::replies.assign(5, {200, "", 0});
  pluginevents::drain(nullptr);
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), tail);
  EXPECT_EQ(Storage.files.at("/plugins/b/events.jsonl"), line + "\n{bad\n" + second + line + tail);
  pluginevents::drain(nullptr, 2);
  EXPECT_EQ(SecureHttpClient::sends, 5u);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, SleepBudgetIsSharedAcrossPlugins) {
  setup({"a", "b"}, manifest, line + line + line);
  SecureHttpClient::replies.assign(6, {200, "", 1000});
  pluginevents::drain(nullptr, 4, {4, 15000});
  EXPECT_EQ(SecureHttpClient::sends, 4u);
  EXPECT_EQ(Storage.files["/plugins/b/events.jsonl"], line + line);
}

TEST(PluginDrainBudget, SleepDeadlineStopsRetries) {
  setup({"a"}, grant, line);
  SecureHttpClient::replies = {{401, "", 15000}, {200, "", 0}};
  pluginevents::drain(nullptr, 4, {4, 15000});
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

TEST(PluginDrainBudget, FailedAttemptCountsAndKeepsQueue) {
  setup({"a", "b"}, manifest, line + line);
  SecureHttpClient::replies = {{500, "", 1000}, {200, "", 1000}, {200, "", 1000}};
  pluginevents::drain(nullptr, 4, {3, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line + line);
  EXPECT_FALSE(Storage.exists("/plugins/b/events.jsonl"));
}

TEST(PluginDrainBudget, AttemptCapStopsLaterPlugins) {
  setup({"a", "b"}, manifest, line + line + line);
  SecureHttpClient::replies = {{200, "", 1000}, {200, "", 1000}, {200, "", 1000}, {200, "", 1000}};
  pluginevents::drain(nullptr, 4, {3, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
  EXPECT_EQ(Storage.files["/plugins/b/events.jsonl"], line + line + line);
}

TEST(PluginDrainBudget, AuthMintAndRetryUseSlots) {
  setup({"a"}, grant, line + second);
  Storage.files["/plugins/a/token.json"] = R"({"token":"old"})";
  SecureHttpClient::replies = {
      {401, "", 1000}, {200, R"({"access_token":"new"})", 1000}, {200, "", 1000}, {200, "", 1000}};
  pluginevents::drain(nullptr, 4, {3, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_EQ(httptransfer::modes, (std::vector<int32_t>{0, 1, 0, 1, 0, 1}));
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], second);
  EXPECT_EQ(Storage.files["/plugins/a/token.json"], R"({"token":"new"})");
}

TEST(PluginDrainBudget, DeadlineDuringResponseStopsAuthAndRetry) {
  setup({"a"}, grant, line);
  SecureHttpClient::replies = {{401, "", 5000}, {200, "", 0}};
  pluginevents::drain(nullptr, 4, {3, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

TEST(PluginDrainBudget, AttemptLimitWithoutDeadline) {
  setup({"a"}, manifest, line + line + line);
  SecureHttpClient::replies = {{200, "", 1000}, {200, "", 1000}, {200, "", 1000}};
  pluginevents::drain(nullptr, 4, {2, 0});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

TEST(PluginDrainBudget, DeadlineWithoutAttemptLimit) {
  setup({"a"}, manifest, line + line + line);
  SecureHttpClient::replies = {{200, "", 2000}, {200, "", 3000}, {200, "", 0}};
  pluginevents::drain(nullptr, 4, {0, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line + line);
}

TEST(PluginDrainBudget, DefaultLimitsKeepOnlyLineCap) {
  setup({"a"}, manifest, line + line + line);
  SecureHttpClient::replies = {{200, "", 6000}, {200, "", 6000}, {200, "", 6000}};
  pluginevents::drain(nullptr, 4);
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, FailureKeepsOrder) {
  setup({"a"}, manifest, line + second + line);
  SecureHttpClient::replies = {{200, "", 1}, {500, "", 1}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], second + line);
}

TEST(PluginDrainBudget, TransportFailureCostsSlot) {
  setup({"a", "b"}, manifest, line + second);
  SecureHttpClient::replies = {{-1, "", 0}, {200, "", 0}};
  pluginevents::drain(nullptr, 4, {1, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line + second);
  EXPECT_EQ(Storage.files["/plugins/b/events.jsonl"], line + second);
}

TEST(PluginDrainBudget, DeadlineDuringMintKeepsOldToken) {
  setup({"a"}, grant, line);
  Storage.files["/plugins/a/token.json"] = R"({"token":"old"})";
  SecureHttpClient::replies = {{401, "", 1000}, {200, R"({"access_token":"new"})", 4000}, {200, "", 0}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
  EXPECT_EQ(Storage.files["/plugins/a/token.json"], R"({"token":"old"})");
}

TEST(PluginDrainBudget, AuthNeedsFreeSlots) {
  for (const size_t limit : {1, 2}) {
    setup({"a"}, grant, line);
    SecureHttpClient::replies = {{403, "", 1}, {200, R"({"access_token":"new"})", 1}, {200, "", 1}};
    pluginevents::drain(nullptr, 4, {limit, 5000});
    EXPECT_EQ(SecureHttpClient::sends, limit);
    EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
  }
}

TEST(PluginDrainBudget, FailedMintStopsRetry) {
  setup({"a"}, grant, line);
  SecureHttpClient::replies = {{401, "", 1}, {500, "", 1}, {200, "", 1}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

// The server may have acted on a request whose response was lost; the replay
// must carry the same event ID so the server can deduplicate.
TEST(PluginDrainBudget, ReplayAfterLostResponseKeepsId) {
  const std::string echo =
      R"({"events":{"sleep.enter":{"request":{"url":"https://example.test/{event.id}","body":"{event.id}"}}}})";
  setup({"a"}, echo, line);
  SecureHttpClient::replies = {{-1, "", 1}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
  SecureHttpClient::replies.push_back({200, "", 1});
  pluginevents::drain(nullptr, 4, {4, 5000});
  ASSERT_EQ(SecureHttpClient::sent.size(), 2u);
  EXPECT_EQ(SecureHttpClient::sent[0].url, "https://example.test/stable-1");
  EXPECT_EQ(SecureHttpClient::sent[1].body, SecureHttpClient::sent[0].body);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, CancelDuringDownloadKeepsPreviousFile) {
  setup({"a"}, download, line);
  Storage.files["/frame.dat"] = "previous bytes";
  SecureHttpClient::replies = {{200, "partial replacement", 5000}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(Storage.files["/frame.dat"], "previous bytes");
  EXPECT_FALSE(Storage.exists("/frame.dat.part"));
  EXPECT_FALSE(Storage.exists("/frame.dat.bak"));
  EXPECT_EQ(httptransfer::modes, (std::vector<int32_t>{0, 1}));
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

TEST(PluginDrainBudget, CancelDuringResponseBodyKeepsQueue) {
  setup({"a"}, manifest, line);
  SecureHttpClient::replies = {{200, "acknowledged", 5000}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], line);
}

TEST(PluginDrainBudget, CompletedDownloadIsKeptAfterDeadline) {
  setup({"a"}, download, line);
  Storage.files["/frame.dat"] = "previous bytes";
  SecureHttpClient::replies = {{200, "replacement", 1, 5000, false}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(Storage.files["/frame.dat"], "replacement");
  EXPECT_FALSE(Storage.exists("/frame.dat.part"));
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, CompletedRequestIsKeptAfterDeadline) {
  setup({"a"}, manifest, line + second);
  SecureHttpClient::replies = {{200, "", 1, 5000, false}, {200, "", 1}};
  pluginevents::drain(nullptr, 4, {4, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], second);
}

TEST(PluginDrainBudget, DownloadOnLastSlotCommits) {
  setup({"a"}, download, line);
  Storage.files["/frame.dat"] = "previous bytes";
  SecureHttpClient::replies = {{200, "replacement", 1}};
  pluginevents::drain(nullptr, 4, {1, 5000});
  EXPECT_EQ(Storage.files["/frame.dat"], "replacement");
  EXPECT_EQ(library::marks, 0u);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, MarksLibraryAfterBookInstallBeforeRemovingOutbox) {
  setup({"a"}, R"({"events":{"sleep.enter":{"download":{"url":"https://example.test/book","dest":"/book.txt"}}}})",
        line);
  Storage.files["/book.txt"] = "previous bytes";
  SecureHttpClient::replies = {{500, "", 1}, {200, "replacement", 1}};
  pluginevents::drain(nullptr, 4, {1, 5000});
  EXPECT_EQ(library::marks, 0u);
  EXPECT_EQ(Storage.files.at("/book.txt"), "previous bytes");
  pluginevents::drain(nullptr, 4, {1, 5000});
  EXPECT_EQ(library::marks, 1u);
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, SubstitutionOrderAndScratchLifetimeAcrossQueuedLines) {
  const std::string handlers =
      R"({"config":{"file":"config.json"},"events":{"sleep.enter":{"request":{"url":"https://example.test/{event.id}","body":"{cfg.link}|{meta.id}|{event.ts}|{event.v}|{event.flag}"},"toast":"sleep {event.id}"},"reader.exit":{"request":{"url":"https://example.test/exit"},"toast":"exit {event.v}"}}})";
  const std::string first =
      R"({"e":"sleep.enter","ts":-12345678901234567,"vars":{"path":"/book.txt","v":"old","v":"a\\b","flag":true}})"
      "\n";
  const std::string last = R"({"e":"reader.exit","vars":{"v":42}})"
                           "\n";
  setup({"a"}, handlers, "invalid\n" + first + second + last);
  Storage.files["/plugins/a/config.json"] = R"({"link":"{meta.id}"})";
  Storage.files["/book.txt.meta.json"] = R"({"id":007})";
  SecureHttpClient::replies = {{204, "", 1}, {204, "", 1}, {500, "", 1}, {204, "", 1}};
  GfxRenderer renderer;
  pluginevents::drain(&renderer, 4);
  ASSERT_EQ(SecureHttpClient::sent.size(), 3u);
  EXPECT_EQ(SecureHttpClient::sent[0].url, "https://example.test/");
  EXPECT_EQ(SecureHttpClient::sent[0].body, "7|7|-12345678901234|a\\b|");
  EXPECT_EQ(SecureHttpClient::sent[1].body, "{meta.id}|{meta.id}|2|{event.v}|{event.flag}");
  EXPECT_EQ(SecureHttpClient::sent[2].url, "https://example.test/exit");
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), last);
  EXPECT_EQ(renderer.messages, (std::vector<std::string>{"sleep ", "sleep stable-2"}));
  pluginevents::drain(&renderer, 4);
  EXPECT_EQ(renderer.messages, (std::vector<std::string>{"sleep ", "sleep stable-2", "exit 42"}));
  EXPECT_FALSE(Storage.exists("/plugins/a/events.jsonl"));
}

TEST(PluginDrainBudget, LineCapIndependentOfAttempts) {
  setup({"a"}, manifest, line + second);
  SecureHttpClient::replies = {{200, "", 1}, {200, "", 1}};
  pluginevents::drain(nullptr, 1);
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], second);
}

TEST(PluginDrainBudget, ElapsedTimeSurvivesMillisWrap) {
  setup({"a"}, manifest, line + second);
  freeink::fakeNow = UINT32_MAX - 1000;
  SecureHttpClient::replies = {{200, "", 4000}, {200, "", 1000}};
  pluginevents::drain(nullptr, 4, {0, 5000});
  EXPECT_EQ(SecureHttpClient::sends, 2u);
  EXPECT_EQ(Storage.files["/plugins/a/events.jsonl"], second);
}

TEST(PluginHttpAbort, CancelBeforeSendStartsNoTransport) {
  setup({}, manifest, "");
  String response;
  const pluginhttp::Headers headers;
  EXPECT_EQ(pluginhttp::request(nullptr, "https://example.test/", "GET", "", headers, response, 1024, nullptr,
                                [] { return true; }),
            -1);
  EXPECT_EQ(pluginhttp::requestToFile(nullptr, "https://example.test/", "GET", "", headers, "/new.part", 1024,
                                      [] { return true; }),
            -1);
  EXPECT_TRUE(httptransfer::modes.empty());
  SecureHttpClient::beginDelayMs = 5000;
  EXPECT_EQ(pluginhttp::request(nullptr, "https://example.test/", "GET", "", headers, response, 1024, nullptr,
                                [] { return freeink::fakeNow >= 5000; }),
            -1);
  freeink::fakeNow = 0;
  EXPECT_EQ(pluginhttp::requestToFile(nullptr, "https://example.test/", "GET", "", headers, "/new.part", 1024,
                                      [] { return freeink::fakeNow >= 5000; }),
            -1);
  EXPECT_EQ(SecureHttpClient::sends, 0u);
  EXPECT_EQ(httptransfer::modes, (std::vector<int32_t>{0, 1, 0, 1}));
  EXPECT_FALSE(Storage.exists("/new.part"));
}

}  // namespace
