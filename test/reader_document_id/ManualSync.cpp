#include <KOReaderDocumentId.h>
#include <xp_epub_session.h>

#include <cassert>
#include <string>
#include <vector>

#include "ReaderSync.h"
#include "Trace.h"

extern "C" uint8_t xp_test_sync_completion(bool);
extern "C" uint8_t xp_test_ko_auth(bool, bool);
void syncSettingsCases();
void installSyncSettings(XpEpubLeaves&, XpAppRuntime&);
struct readerSync::Records {};
namespace {
std::vector<std::string> trace;
std::string filenameHash;
uint32_t fetch, uploadResult;
bool smart, clippings;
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

const readerSync::Physical XP_READER_SYNC = {
    .create =
        [](XpSyncSpan path) {
          assert(copy(path) == "/session.epub");
          return new readerSync::Records;
        },
    .destroy =
        [](readerSync::Records* io) {
          trace.emplace_back("drop");
          delete io;
        },
    .options =
        [](float pct) {
          assert(pct == .25f);
          return XpKoOptions{.local_percentage = pct, .smart = smart, .clippings = clippings, .rich = 1};
        },
    .filename = [] { return true; },
    .http = [] { return &http; },
    .stop = [] { trace.emplace_back("stop"); },
    .hash =
        [](readerSync::Records&, bool alternate, XpSyncSpan hash) {
          if (!alternate) assert(copy(hash) == filenameHash);
          trace.emplace_back(alternate ? "alternate" : "primary");
          return true;
        },
    .release = [](readerSync::Records&) { trace.emplace_back("release"); },
    .write =
        [](readerSync::Records&, XpSyncSpan path, float pct, const XpSyncRich* rich) {
          assert(copy(path) == "/body/DocFragment[1]/body/p[3]" && pct == .25f);
          assert(rich && rich->pct == 250000 && rich->page == 2 && rich->pages == 10);
          trace.emplace_back("write");
        },
    .forget = [](void*) { trace.emplace_back("forget"); },
    .prepareHome =
        [] {
          trace.emplace_back("home");
          return false;
        }};

extern "C" void xp_reader_sync_extensions(void*) { trace.emplace_back("extensions"); }
extern "C" uint32_t xp_reader_sync_request(void* records, uint8_t upload, bool alternate) {
  if (upload >= 2) {
    assert(!records && !alternate && upload <= 3);
    trace.emplace_back(upload == 2 ? "login" : "register");
    return fetch;
  }
  assert(records);
  trace.emplace_back(upload ? "put" : alternate ? "get-other" : "get");
  return upload ? uploadResult : fetch;
}

void manualSyncCases(XpEpubLeaves& leaves, XpAppRuntime& runtime, XpAppResources& resources) {
  static XpAppLegacy legacy{};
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
  const XpAppPlatform platform{&legacy, &resources, &runtime, &leaves};
  XpAppCompatibility compatibility{};
  assert(xp_app_init(&platform, &compatibility) == XP_APP_OK);
  syncSettingsCases();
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
  filenameHash = KOReaderDocumentId::calculateFromFilename("/session.epub");
  const auto finish = [](std::vector<std::string> expected) {
    expected.insert(expected.end(), {"forget", "disconnect", "delay", "restart", "drop"});
    assert(trace == expected);
  };
  for (bool automatic : {false, true}) {
    smart = automatic;
    for (auto result : {1u, 2u, 3u, 4u, 5u, 6u, 7u, 8u}) {
      fetch = result;
      const bool upload = fetch == 6;
      for (uint32_t code = 0; code <= unsigned(upload); ++code) {
        document_test::sample = -1;
        document_test::openFail = false;
        document_test::seekFail = document_test::readFail = -1;
        uploadResult = code;
        trace.clear();
        const auto phase = xp_test_sync_completion(upload && !smart);
        assert(phase == (upload && !code ? XP_KO_UPLOADED : XP_KO_FAILED));
        std::vector<std::string> expected{"awake", "paint", "get-ps", "no-ps", "primary", "wait", "extensions", "get"};
        if (smart) expected.insert(expected.end(), {"alternate", "get-other"});
        if (!upload || !smart) expected.insert(expected.end(), {"paint", "release", "restore"});
        if (upload) {
          expected.insert(expected.end(), {"wait", "write", "get-ps", "no-ps", "put", "restore", "stop"});
          if (!code) expected.emplace_back("paint");
          expected.emplace_back("release");
          if (smart) expected.emplace_back("restore");
        }
        finish(expected);
      }
    }
  }
  // A clipping failure still attempts extensions, then stops before GET.
  clippings = true;
  trace.clear();
  assert(xp_test_sync_completion(false) == XP_KO_FAILED);
  finish({"awake", "paint", "get-ps", "no-ps", "primary", "wait", "extensions", "paint", "release", "restore"});
}
