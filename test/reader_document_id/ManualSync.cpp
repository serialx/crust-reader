#include <KOReaderDocumentId.h>
#include <xp_epub_session.h>

#include <cassert>
#include <string>
#include <vector>

#include "../../lib/KOReaderSync/KOReaderAccount.h"
#include "../../src/sync/SyncText.inc"
#include "ReaderSync.h"
#include "Trace.h"

extern "C" uint8_t xp_test_sync_completion(bool);
extern "C" uint8_t xp_test_ko_auth(bool, bool);
void syncSettingsCases();
void installSyncSettings(XpEpubLeaves&, XpAppRuntime&);
namespace {
std::vector<std::string> trace;
std::string filenameHash;
uint32_t fetch, uploadResult;
bool smart;
const XpHttpRadioLeaves radio{[](int32_t* mode) {
                                trace.emplace_back("get-ps");
                                *mode = 1;
                                return 0;
                              },
                              [](int32_t mode) {
                                trace.emplace_back(mode == 0 ? "no-ps" : "restore");
                                return 0;
                              }};
const XpHttpLeaves http{.radio = &radio};
std::string copy(XpSyncSpan text) { return {reinterpret_cast<const char*>(text.data), text.len}; }
}  // namespace

const readerSync::Physical XP_READER_SYNC = {.http = [] { return &http; },
                                             .stop = [] { trace.emplace_back("stop"); },
                                             .forget = [](void*) { trace.emplace_back("forget"); },
                                             .prepareHome =
                                                 [] {
                                                   trace.emplace_back("home");
                                                   return false;
                                                 }};

namespace {
uint32_t result;
bool authenticating;
int status() {
  constexpr int codes[] = {200, 0, -1, 401, 503, 200, 404, 0, 402};
  return codes[result];
}
}  // namespace
extern "C" XpSyncAccount xp_extension_account() {
  trace.emplace_back("extensions");
  return {};
}
extern "C" {
std::string requestUrl, requestBody;
unsigned requests;
void xp_ko_open(void*) {
  requestUrl.clear();
  requestBody.clear();
  if (authenticating) {
    result = fetch ? 3 : 0;
    return;
  }
  const bool put = requests == (smart ? 2 : 1);
  trace.emplace_back(put ? "put" : requests ? "get-other" : "get");
  result = put ? uploadResult : fetch;
  ++requests;
}
void xp_ko_close(void*) {}
XpKoAccount xp_ko_account() { return {{reinterpret_cast<const uint8_t*>("x"), 1}, {}, result != 1, 0}; }
XpSyncSpan xp_ko_secret(void*, bool) { return {}; }
XpKoHeader xp_ko_custom(size_t) { return {}; }
void xp_ko_status(int) {}
void xp_ko_url(void*, XpSyncSpan part) {
  if (part.len) requestUrl += copy(part);
}
void xp_ko_body(void*, XpSyncSpan part) {
  if (part.len) requestBody += copy(part);
}
XpKoHeap xp_ko_heap(void*) { return result == 7 ? XpKoHeap{} : XpKoHeap{60000, 30000}; }
bool xp_ko_begin(void*) { return true; }
void xp_ko_header(void*, XpSyncSpan, XpSyncSpan) {}
int xp_ko_get(void*) {
  if (authenticating)
    trace.emplace_back("login");
  else {
    assert(requestUrl.find("/syncs/progress/") != std::string::npos);
    assert((requestUrl.find(filenameHash) != std::string::npos) == (requests == 1));
  }
  return status();
}
int xp_ko_send(void*, const char* method) {
  if (authenticating) {
    assert(std::string(method) == "POST");
    trace.emplace_back("register");
  } else {
    assert(std::string(method) == "PUT");
    assert(requestBody.find(filenameHash) != std::string::npos);
    assert(requestBody.find("/body/DocFragment[1]/body/p[3]") != std::string::npos);
    assert(requestBody.find(R"("percentage":0.25)") != std::string::npos);
    assert(requestBody.find(R"("pctQ":250000,"spine":0,"page":2,"pages":10)") != std::string::npos);
  }
  return status();
}
XpSyncSpan xp_ko_response(void*) { return {}; }
void xp_ko_end(void*) {}
void xp_ko_log(void*, uint32_t, int32_t, const XpKoOutput*) {}
}

void manualSyncCases(XpEpubLeaves& leaves, XpAppRuntime& runtime, XpAppResources& resources) {
  leaves.clipping_physical = nullptr;
  leaves.log_enabled = [](uint8_t) -> uint8_t { return 0; };
  leaves.has_sync_credentials = []() -> uint8_t { return 0; };
  leaves.sync_disable_sleep = [] { trace.emplace_back("awake"); };
  leaves.child_wait_paint = [] { trace.emplace_back("wait"); };
  leaves.wifi_connected = []() -> uint8_t { return 1; };
  leaves.wifi_disconnect = [](uint8_t off) {
    assert(!off);
    trace.emplace_back("disconnect");
  };
  leaves.restart_reader = [](uint8_t stage) -> uint8_t {
    assert(stage == XP_EPUB_RESTART_PREPARE);
    trace.emplace_back("restart");
    return 0;
  };
  runtime.notify_render = [] { trace.emplace_back("paint"); };
  runtime.delay_ms = [](uint32_t ms) {
    assert(ms == 30);
    trace.emplace_back("delay");
  };
  runtime.now_ms = []() -> uint32_t { return 20; };
  resources.language = []() -> uint8_t { return 0; };
  installSyncSettings(leaves, runtime);
  runtime.wifi_active = []() -> uint8_t { return 1; };
  const XpAppPlatform platform{&resources, &runtime, &leaves};
  XpAppCompatibility compatibility{};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  syncSettingsCases();
  // This fixture has no metadata callbacks. Match its original option loan.
  ko::xp_ko_storage()->options[2] = 0;
  authenticating = true;
  for (bool signup : {false, true}) {
    for (bool cancelled : {false, true}) {
      for (fetch = 0; fetch <= 8; ++fetch) {
        trace.clear();
        assert(xp_test_ko_auth(signup, cancelled) == (cancelled || fetch ? XP_KO_FAILED : XP_KO_AUTHENTICATED));
        std::vector<std::string> expected;
        if (!cancelled) expected.insert(expected.end(), {"get-ps", "no-ps", signup ? "register" : "login", "restore"});
        expected.insert(expected.end(), {"paint", "forget", "disconnect", "delay", "home"});
        assert(trace == expected);
      }
    }
  }
  authenticating = false;
  filenameHash = KOReaderDocumentId::calculateFromFilename("/session.epub");
  const auto finish = [](std::vector<std::string> expected) {
    expected.insert(expected.end(), {"forget", "disconnect", "delay", "restart"});
    assert(trace == expected);
  };
  for (bool automatic : {false, true}) {
    smart = automatic;
    ko::xp_ko_storage()->options[4] = automatic;
    for (auto result : {1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u}) {
      fetch = result;
      const bool upload = fetch == 6;
      for (uint32_t code = 0; code <= unsigned(upload); ++code) {
        document_test::sample = -1;
        document_test::openFail = false;
        document_test::seekFail = document_test::readFail = -1;
        requests = 0;
        uploadResult = code;
        trace.clear();
        const auto phase = xp_test_sync_completion(upload && !smart);
        assert(phase == (upload && !code ? XP_KO_UPLOADED : XP_KO_FAILED));
        std::vector<std::string> expected{"awake", "paint", "get-ps", "no-ps", "wait", "extensions", "get"};
        if (smart) expected.insert(expected.end(), {"get-other"});
        if (!upload || !smart) expected.insert(expected.end(), {"paint", "restore"});
        if (upload) {
          expected.insert(expected.end(), {"wait", "get-ps", "no-ps", "put", "restore", "stop"});
          if (!code) expected.emplace_back("paint");
          if (smart) expected.emplace_back("restore");
        }
        finish(expected);
      }
    }
  }
  // A clipping failure still attempts extensions, then stops before GET.
  ko::xp_ko_storage()->options[3] = 1;
  trace.clear();
  assert(xp_test_sync_completion(false) == XP_KO_FAILED);
  finish({"awake", "paint", "get-ps", "no-ps", "wait", "extensions", "paint", "restore"});
}
