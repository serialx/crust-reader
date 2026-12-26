// The wire fixture never serializes a request, credential, URL, header or response.
#include <KOReaderSyncClient.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <SyncBridge.h>
#include <xp_sync_exchange.h>

#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <new>

// Use the actual placement type and the same client as the clipping transaction.
#include <ClippingSync.cpp>

#include "../../../src/sync/SyncText.inc"

extern "C" size_t xp_test_sync_transfer(XpSyncSpan, XpSyncSpan, XpSyncSpan, uint8_t*, size_t*);
extern "C" void xp_exchange_log(uint8_t, int) { probe::mark('L', 0); }
namespace probe {
struct Event {
  char op;
  size_t bytes;
};
struct Trace {
  Event events[256];
  size_t used;
};
Trace trace;
bool recording;
size_t refuse;
void mark(char op, size_t n) {
  if (!recording) return;
  assert(trace.used < 256);
  trace.events[trace.used++] = {op, n};
}
void start() {
  trace = {};
  recording = true;
  available = 40000;
  largest = 20000;
  failClient = refuse = 0;
  beginOk = complete = true;
  code = 200;
  overflow = false;
  chunk = 4;
}
void finish() {
  recording = false;
  for (size_t i = 0; i < trace.used; i++) std::printf("%c%zu ", trace.events[i].op, trace.events[i].bytes);
  std::puts("");
}
void* allocate(size_t n) {
  mark('A', n);
  if (recording && refuse == n) return nullptr;
  return std::malloc(n);
}
}  // namespace probe
void* operator new(size_t n) {
  probe::mark('N', n);
  void* p = std::malloc(n);
  if (!p) std::abort();
  return p;
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, size_t) noexcept { std::free(p); }
extern "C" void* heap_caps_malloc(size_t n, uint32_t) { return probe::allocate(n); }
extern "C" void* heap_caps_aligned_alloc(size_t alignment, size_t n, uint32_t) {
  assert(alignment <= alignof(std::max_align_t));
  return probe::allocate(n);
}
extern "C" void* heap_caps_realloc(void* p, size_t n, uint32_t) {
  probe::mark('A', n);
  if (probe::recording && n == probe::refuse) return nullptr;
  return std::realloc(p, n);
}
extern "C" void heap_caps_free(void* p) { std::free(p); }
namespace probe {
void compareOwned(const std::string& hash, const std::string& path, bool put, int status) {
  const auto frozen = trace;
  const auto free = available;
  const auto block = largest;
  const auto refuseBytes = refuse;
  const auto http = code;
  const auto begin = beginOk;
  expect(put ? Request::Push : Request::Pull);
  available = free;
  largest = block;
  refuse = refuseBytes;
  code = http;
  beginOk = begin;
  auto actual = xp_ko_test_progress(&hash, const_cast<std::string*>(&path), put, [] {
    trace = {};
    recording = true;
  });
  recording = false;
  assert(actual == unsigned(status) && trace.used == frozen.used);
  for (size_t i = 0; i < trace.used; ++i) {
    assert(trace.events[i].op == frozen.events[i].op && trace.events[i].bytes == frozen.events[i].bytes);
  }
}
void checkWire() {
  KOReaderProgress p{};
  p.document = std::string(32, 'd');
  p.progress = "/body/DocFragment[1]/body/p[1]";
  const auto hash = p.document;
  response = R"({"progress":"/body[1]/DocFragment[3]/body[1]/p[9]","percentage":0.25,"position":{"pages":0,"para":3}})";
  for (auto kind : {Request::Auth, Request::Create, Request::Push, Request::Pull}) {
    expect(kind);
    start();
    available = 35000;
    switch (kind) {
      case Request::Auth:
        assert(KOReaderSyncClient::authenticate() == 0);
        break;
      case Request::Create:
        assert(KOReaderSyncClient::createUser() == 0);
        break;
      case Request::Push:
        assert(KOReaderSyncClient::updateProgress(p) == 0);
        break;
      case Request::Pull:
        assert(KOReaderSyncClient::getProgress(hash, p) == 0);
        break;
      default:
        std::abort();
    }
    assert(fields == count);
    finish();
    if (kind == Request::Push || kind == Request::Pull) compareOwned(hash, p.progress, kind == Request::Push, 0);
  }
  assert(p.progress == "/body/DocFragment[3]/body/p[9]" && p.position && p.position->totalPages == 1);
  for (int i = 0; i < 4; ++i) {
    expect(Request::Pull);
    start();
    if (i == 0) available = 34999;
    if (i == 1) largest = 19999;
    if (i == 2) beginOk = false;
    if (i == 3) code = 204;
    const int status = KOReaderSyncClient::getProgress(hash, p);
    assert(status == (i < 2 ? 7 : i == 2 ? 2 : 6));
    finish();
    compareOwned(hash, p.progress, false, status);
  }
  expect(Request::Pull);
  start();
  refuse = 8;
  assert(KOReaderSyncClient::getProgress(hash, p) == KOReaderSyncClient::JSON_ERROR);
  finish();
  compareOwned(hash, p.progress, false, KOReaderSyncClient::JSON_ERROR);
  syncCredentials.account.clear();
  start();
  assert(KOReaderSyncClient::authenticate() == 1 && trace.used == 0);
  finish();
}
void checkBuffers() {
  static uint8_t output[32768];
  const std::string url = "https://sync.test/probe";
  const std::string payload = "{}";
  for (int i = 0; i < 9; ++i) {
    for (auto kind : {Request::Clip, Request::Extension}) {
      expect(kind);
      start();
      if (i == 1) available--;
      if (i == 2) largest--;
      if (i == 3) failClient = sizeof(freeink::SecureHttpClient);
      if (i == 4) refuse = failClient = 32768;
      if (i == 5) complete = false;
      if (i == 6) chunk = 32767;
      if (i == 7) chunk = 32768;
      if (i == 8) code = 500;
      size_t got = 0;
      if (kind == Request::Clip) {
        alignas(Slot) unsigned char storage[sizeof(Slot)];
        auto& slot = *reinterpret_cast<Slot*>(storage);
        XpAppText base{};
        auto* bytes = xp_clip_open(&slot, &base);
        assert(bool(bytes) == (i == 0 || i >= 5));
        if (bytes) {
          xp_clip_url(&slot, &base, 1);
          assert(xp_clip_begin(&slot, {}));
          for (size_t n = 0; n < xp_clip_headers(); ++n) xp_clip_custom(&slot, n);
          xp_clip_auth(&slot, false);
          bool done = false;
          auto status = xp_clip_send(&slot, "GET", 0, &got, &done);
          assert(status == code && done == complete && overflow == (i == 7));
          if (status != 200 || !done) got = 0;
        }
        xp_clip_close(&slot);
      } else {
        size_t first = 0;
        got = xp_test_sync_transfer(syncSpan(url), {}, syncSpan(payload), output, &first);
      }
      assert(got == (i == 0 ? 4 : i == 6 ? 32767 : 0));
      assert(fields == ((i == 0 || i >= 5) ? count : 0));
      finish();
    }
  }
}
}  // namespace probe
int main() {
  syncCredentials.customHeaders[0] = {"X-Test", "a"};
  syncCredentials.customHeaders[1] = {"Authorization", "b"};
  LOG_ERR("probe", "%s", probe::marker.data());
  assert(probe::leaked);
  probe::leaked = false;
  syncCredentials.account = syncCredentials.password = probe::marker;
  for (auto& header : syncCredentials.customHeaders) header.value = probe::marker;
  probe::checkBuffers();
  probe::checkWire();
  assert(!probe::leaked);
}
