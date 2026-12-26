#include <HalStorage.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <gtest/gtest.h>
#include <xp_plugin.h>

#include <ostream>
#include <string>
#include <string_view>
#include <vector>

#include "../ui_runtime/popup_app.h"
#include "components/UITheme.h"
#include "network/WifiPowerSaveGuard.h"
#include "util/PluginEvents.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"

extern "C" {
#include "../net_diagnostics/legacy/event.inc"
}

uint32_t millis() { return freeink::fakeNow; }
namespace library {
unsigned marks = 0;
}  // namespace library

// The installer now uses the shipping marker path. Observe its actual write open.
extern "C" bool xp_card_exists(const char* p) { return std::string_view(p) == "/.crosspoint"; }
extern "C" bool xp_card_write_open(HalFile*, const char* path) {
  ++library::marks;
  EXPECT_STREQ(path, "/.crosspoint/library.dirty");
  EXPECT_EQ(Storage.files.at("/book.txt"), "replacement");
  EXPECT_FALSE(Storage.exists("/book.txt.part"));
  EXPECT_FALSE(Storage.exists("/book.txt.bak"));
  EXPECT_TRUE(Storage.exists("/plugins/a/events.jsonl"));
  return true;
}
extern "C" bool xp_card_close(HalFile*) { return true; }
extern "C" void xp_card_drop(HalFile*) {}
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

// The drain returns to its root to draw. What a person sees must not move:
// each toast follows its own request and precedes the next one, and its queue
// is still whole on the card.
struct Shown {
  std::string text;
  size_t sends;
  std::string a, b;
  bool operator==(const Shown&) const = default;
};
std::ostream& operator<<(std::ostream& out, const Shown& s) {
  return out << s.text << " after " << s.sends << " a=" << s.a << " b=" << s.b;
}
// The Rust popup layer gets the message. It needs a zero byte at the end.
GfxRenderer* panel = nullptr;
void showOn(GfxRenderer& renderer) {
  static const bool installed = [] {
    installPopupApp([](XpAppText text) -> XpUiRect {
      const auto* message = reinterpret_cast<const char*>(text.data);
      EXPECT_EQ(strlen(message), text.len);
      GUI.drawPopup(*panel, message);
      return {};
    });
    return true;
  }();
  EXPECT_TRUE(installed);
  panel = &renderer;
}
std::vector<Shown> drainShowing(size_t lines, pluginevents::DrainLimits limits = {}) {
  std::vector<Shown> shown;
  GfxRenderer renderer;
  renderer.onPopup = [&] {
    const auto queue = [](const char* path) { return Storage.exists(path) ? Storage.files.at(path) : "gone"; };
    shown.push_back({renderer.messages.back(), SecureHttpClient::sends, queue("/plugins/a/events.jsonl"),
                     queue("/plugins/b/events.jsonl")});
  };
  showOn(renderer);
  pluginevents::drain(&renderer, lines, limits);
  return shown;
}
const std::string toasting =
    R"({"events":{"sleep.enter":{"request":{"url":"https://example.test/{event.id}"},"toast":"{event.id} {meta.t}"}}})";

TEST(PluginDrainToast, ZeroLinesAndSilentDeliveryNeverDraw) {
  setup({"a"}, toasting, "\n" + line + second);
  SecureHttpClient::replies.assign(2, {200, "", 1});
  GfxRenderer renderer;
  showOn(renderer);
  pluginevents::drain(&renderer, 0);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), "\n" + line + second);
  EXPECT_EQ(SecureHttpClient::sends, 0u);
  pluginevents::drain(nullptr, 1);
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), second);
  EXPECT_TRUE(renderer.messages.empty());
}

TEST(PluginDrainToast, DrawAfterRadioRestoreBeforeRewriteAndRecheckClock) {
  setup({"a"}, toasting, line + second);
  SecureHttpClient::replies.assign(2, {200, "", 1});
  GfxRenderer renderer;
  showOn(renderer);
  renderer.onPopup = [&] {
    EXPECT_EQ(httptransfer::modes, (std::vector<int32_t>{0, 1}));
    EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), line + second);
    EXPECT_EQ(freeink::fakeNow, 1u);
    freeink::fakeNow = 15000;
  };
  pluginevents::drain(&renderer, 4, {4, 15000});
  EXPECT_EQ(renderer.messages, (std::vector<std::string>{"stable-1 {meta.t}"}));
  EXPECT_EQ(SecureHttpClient::sends, 1u);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), second);
}

TEST(PluginDrainToast, EachToastPrecedesTheNextRequestAndItsQueueRemoval) {
  setup({"a", "b"}, toasting, line + second);
  SecureHttpClient::replies.assign(4, {200, "", 1});
  EXPECT_EQ(drainShowing(4), (std::vector<Shown>{{"stable-1 {meta.t}", 1, line + second, line + second},
                                                 {"stable-2 {meta.t}", 2, line + second, line + second},
                                                 {"stable-1 {meta.t}", 3, "gone", line + second},
                                                 {"stable-2 {meta.t}", 4, "gone", line + second}}));
  EXPECT_FALSE(Storage.exists("/plugins/b/events.jsonl"));
}

TEST(PluginDrainToast, AZeroByteEndsTheMessage) {
  setup({"a"},
        R"({"events":{"sleep.enter":{"request":{"url":"https://example.test/"},"toast":"cut\u0000here {event.id}"}}})",
        line);
  SecureHttpClient::replies.assign(1, {200, "", 1});
  const auto shown = drainShowing(4);
  ASSERT_EQ(shown.size(), 1u);
  EXPECT_EQ(shown[0].text, "cut");
}

TEST(PluginDrainToast, LineLimitAfterAToastStopsBothPluginsAndKeepsTheSuffix) {
  setup({"a", "b"}, toasting, line + second);
  SecureHttpClient::replies.assign(1, {200, "", 1});
  EXPECT_EQ(drainShowing(1), (std::vector<Shown>{{"stable-1 {meta.t}", 1, line + second, line + second}}));
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), second);
  EXPECT_EQ(Storage.files.at("/plugins/b/events.jsonl"), line + second);
}

TEST(PluginDrainToast, FailureAfterAToastKeepsTheFailedLine) {
  setup({"a", "b"}, toasting, line + second);
  SecureHttpClient::replies = {{200, "", 1}, {500, "", 1}, {500, "", 1}};
  EXPECT_EQ(drainShowing(4), (std::vector<Shown>{{"stable-1 {meta.t}", 1, line + second, line + second}}));
  EXPECT_EQ(SecureHttpClient::sends, 3u);
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), second);
  EXPECT_EQ(Storage.files.at("/plugins/b/events.jsonl"), line + second);
}

TEST(PluginDrainToast, SleepLimitsAreCheckedAgainAfterAToast) {
  setup({"a", "b"}, toasting, line + second);
  SecureHttpClient::replies = {{200, "", 15000, 0, false}, {200, "", 1}};
  EXPECT_EQ(drainShowing(4, {1, 0}), (std::vector<Shown>{{"stable-1 {meta.t}", 1, line + second, line + second}}));
  EXPECT_EQ(Storage.files.at("/plugins/a/events.jsonl"), second);
  EXPECT_EQ(Storage.files.at("/plugins/b/events.jsonl"), line + second);
}

TEST(PluginDrainToast, RenewedTokenAndMetadataStayWithTheirLines) {
  const std::string renewing =
      R"({"token":{"file":"token.json"},"auth":{"type":"password","request":{"url":"https://example.test/auth"}},"events":{"sleep.enter":{"request":{"url":"https://example.test/{token}/{meta.t}"},"toast":"{token} {meta.t}"}}})";
  const std::string book = R"({"e":"sleep.enter","id":"3","vars":{"path":"/book.txt"}})"
                           "\n";
  setup({"a"}, renewing, book + line);
  Storage.files["/plugins/a/token.json"] = R"({"token":"old"})";
  Storage.files["/book.txt.meta.json"] = R"({"t":"title"})";
  SecureHttpClient::replies = {{401, "", 1}, {200, R"({"access_token":"new"})", 1}, {200, "", 1}, {200, "", 1}};
  EXPECT_EQ(drainShowing(4),
            (std::vector<Shown>{{"new title", 3, book + line, "gone"}, {"new {meta.t}", 4, book + line, "gone"}}));
  ASSERT_EQ(SecureHttpClient::sent.size(), 4u);
  EXPECT_EQ(SecureHttpClient::sent[3].url, "https://example.test/new/{meta.t}");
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
  showOn(renderer);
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

}  // namespace
