#include <HalStorage.h>
#include <KOReaderDocumentId.h>
#include <Logging.h>
#include <esp_rom_md5.h>
#include <xp_epub_session.h>

#include <cstring>
#include <fstream>
#include <iostream>
#include <new>
#include <utility>

#include "BookFixture.h"
#include "legacy/RustReaderDocument.h"
extern "C" bool xp_app_test_document_id(const XpEpubLeaves*, XpAppText, uint8_t*, bool);
[[noreturn]] void unused() { std::abort(); }
XpEpubLeaves leaves;
XpAppRuntime runtime;
XpAppResources resources;
extern "C" void xp_app_test_document_session(const XpEpubLeaves*, const XpAppRuntime*, const XpAppResources*, XpAppText,
                                             bool, bool);
bool subscribed = true;
std::string emitted;
int locks = 0;

extern "C" bool xp_history_filename() { return true; }
extern "C" int32_t xp_history_zone(int64_t start) {
  assert(start == 100);
  return 0;
}
std::string historyId;
extern "C" bool xp_history_write(uint8_t* buffer, size_t n) {
  assert(locks == 0);
  const std::string row(reinterpret_cast<const char*>(buffer + 1), n);
  assert(row.starts_with("{\"doc\":\"" + historyId + "\",\"start\":100,\"secs\":10,\"tz\":0,\"from\":123,\"to\":456,"));
  assert(row.ends_with(",\"path\":\"/session.epub\"}\n"));
  document_test::event("history");
  return true;
}

// Physical fakes observe the actual Rust formatter/emit/append owners.
struct EventCodec {
  std::string line;
};
struct EventFile {
  EventCodec* codec;
  bool open = false;
};
int liveCodecs = 0, liveEventFiles = 0;
static_assert(sizeof(EventCodec) <= sizeof(XpPluginEventStorage));
static_assert(sizeof(EventFile) <= sizeof(XpPluginAppendStorage));
XpPluginSequence* eventCodec(XpPluginEventStorage* storage, XpPluginEmitOps* ops) {
  auto* c = reinterpret_cast<EventCodec*>(storage);
  if (!ops) {
    assert(liveCodecs == 1 && liveEventFiles == 0);
    c->~EventCodec();
    --liveCodecs;
    document_test::event("codec.close");
    return nullptr;
  }
  assert(locks == 0 && liveCodecs == 0);
  // The document-ID file is gone; the attached ReaderBook may still own its ZIP.
  const auto& trace = document_test::trace;
  assert(trace.size() >= 3 && trace[trace.size() - 3] == "close" && trace[trace.size() - 2] == "destroy");
  new (storage) EventCodec;
  ++liveCodecs;
  document_test::event("codec.open");
  static XpPluginSequence sequence{};
  *ops = {c,
          [](void*) -> uint32_t { return 1; },
          [](void*) -> int64_t { return 1000; },
          [](void* raw, XpPluginSpan bytes) {
            static_cast<EventCodec*>(raw)->line.append(reinterpret_cast<const char*>(bytes.data), bytes.len);
            return true;
          },
          nullptr,
          [](void*, size_t) { std::abort(); }};
  return &sequence;
}
void eventAppend(XpPluginAppendStorage* storage, void* event, const XpPluginSubscriber*, XpPluginOps* ops) {
  auto* file = reinterpret_cast<EventFile*>(storage);
  if (!ops) {
    assert(liveEventFiles == 1 && file->open);
    file->~EventFile();
    --liveEventFiles;
    document_test::event("append.close");
    return;
  }
  assert(liveCodecs == 1 && liveEventFiles == 0);
  new (storage) EventFile{static_cast<EventCodec*>(event)};
  ++liveEventFiles;
  *ops = {
      file, [](void* raw, uint32_t operation, uint64_t) -> uint64_t {
        auto& f = *static_cast<EventFile*>(raw);
        switch (operation) {
          case XP_PLUGIN_FILE_OPEN:
            f.open = true;
            return 1;
          case XP_PLUGIN_FILE_SIZE:
            assert(f.open);
            return 0;
          case XP_PLUGIN_FILE_WRITE: {
            assert(f.open && locks == 0);
            const std::string prefix = R"("ts":1000,"vars":{"book":"/session.epub","document":")";
            const auto& line = f.codec->line;
            const size_t start = line.find(prefix);
            assert(start != std::string::npos);
            emitted = line.substr(start + prefix.size(), 32);
            assert(
                line.substr(start + prefix.size() + 32) ==
                R"(","start_time":"100","end_time":"110","duration_seconds":"10","start_progress_bp":"123","end_progress_bp":"456","progress_scale":"10000"}})"
                "\n");
            document_test::event("emit " + emitted);
            return line.size();
          }
          case XP_PLUGIN_FILE_FLUSH:
            assert(f.open);
            return 0;
          default:
            std::abort();
        }
      }};
}
std::string owned(XpAppText text) { return {reinterpret_cast<const char*>(text.data), text.len}; }
struct Result {
  std::string digest;
  std::vector<std::string> trace;
  bool operator==(const Result&) const = default;
};
Result run(bool rust, const std::string& path, uint32_t size, int seek, int shortRead, bool failOpen = false,
           int readError = -1, int zeroRead = -1, bool manual = false) {
  using namespace document_test;
  trace.clear();
  document_test::size = size;
  offset = 0;
  sample = -1;
  seekFail = seek;
  readShort = shortRead;
  openFail = failOpen;
  readFail = readError;
  readZero = zeroRead;
  std::string digest;
  if (rust) {
    uint8_t output[32]{};
    if (xp_app_test_document_id(&leaves, {reinterpret_cast<const uint8_t*>(path.c_str()), path.size()}, output, manual))
      digest.assign(reinterpret_cast<const char*>(output), 32);
  } else {
    digest = KOReaderDocumentId::calculate(path);
  }
  return {digest, trace};
}
void manualSyncCases(XpEpubLeaves&, XpAppRuntime&, XpAppResources&);
// Exercise the frozen operation dispatcher with exactly the offsets and lengths
// of the parent. A displaced seek must change both bytes and the I/O trace.
Result legacy(uint32_t size, bool displaced) {
  document_test::trace.clear();
  document_test::sample = -1;
  document_test::size = size;
  uintptr_t storage[32];
  auto step = [&](uint8_t op, uint32_t value = 0, const uint8_t* input = nullptr, uint8_t* output = nullptr) {
    return readerDocumentIo(storage, op, input, output, value);
  };
  step(0);
  assert(step(2, 0, reinterpret_cast<const uint8_t*>("/book.epub")));
  assert(step(3) == size);
  step(6);
  for (unsigned i = 0; i < 12; ++i) {
    const uint32_t at = i ? 1024u << (2 * (i - 1)) : 0;
    if (at >= size) break;
    assert(step(4, displaced && i == 0 ? 1 : at));
    uint8_t b[1024];
    const auto n = step(5, std::min(1024u, size - at), nullptr, b);
    step(7, n, b);
  }
  uint8_t digest[16];
  step(8, 0, nullptr, digest);
  step(1);
  std::string hex;
  for (auto b : digest) {
    hex += "0123456789abcdef"[b >> 4];
    hex += "0123456789abcdef"[b & 15];
  }
  return {hex, document_test::trace};
}

int main(int argc, char** argv) {
  auto trap = &unused;
  for (size_t i = 0; i < sizeof(leaves); i += sizeof(trap))
    memcpy(reinterpret_cast<char*>(&leaves) + i, &trap, sizeof(trap));
  leaves.log_enabled = [](uint8_t severity) -> uint8_t {
    assert(severity <= 2);
    return document_test::logs;
  };
  leaves.log = [](uint8_t severity, XpAppText origin, XpAppText message) {
    assert(severity <= 1);
    document_test::log(owned(origin).c_str(), "%.*s", int(message.len), message.data);
  };
  assert(argc == 2);
  std::ifstream book(argv[1], std::ios::binary);
  document_test::fixture.assign(std::istreambuf_iterator<char>(book), {});
  assert(document_test::fixture.size() > 1024);
  document_test::logs = false;
  for (uint32_t size : {uint32_t(document_test::fixture.size()), 16385u}) {
    auto actual = run(true, "/book.epub", size, -1, -1);
    assert(actual == legacy(size, false));
    auto fault = legacy(size, true);
    assert(actual.trace != fault.trace && actual.digest != fault.digest);
    document_test::fixture.clear();
  }
  // J5A uses the direct document API even when all unrelated leaves trap.
  // A failed open destroys the slot without closing a file. After a short
  // read only manual sync continues to the next offset.
  using Trace = std::vector<std::string>;
  const Trace failedOpen{"construct", "open /book.epub", "destroy"};
  assert(run(true, "/book.epub", 1025, -1, -1, true).trace == failedOpen);
  const Trace event{"construct", "open /book.epub", "size", "digest.begin", "seek 0", "read 1024", "close", "destroy"};
  assert(run(true, "/book.epub", 1025, -1, 0).trace == event);
  const Trace manual{"construct",     "open /book.epub", "size",      "digest.begin", "seek 0",
                     "read 1024",     "digest.add 512",  "seek 1024", "read 1",       "digest.add 1",
                     "digest.finish", "close",           "destroy"};
  assert(run(true, "/book.epub", 1025, -1, 0, false, -1, -1, true).trace == manual);

  size_t cases = 0, healthyCases = 0, rejectedCases = 0;
  std::vector<uint32_t> sizes{0, 1, 1023, 1024, 1025, 2048, 0x7fffffff, 0x80000000, 0x80000001, UINT32_MAX};
  auto sampleOffset = [](int sample) -> uint32_t { return sample == 0 ? 0 : 1024u << (2 * (sample - 1)); };
  for (int sample = 1; sample < 12; ++sample) {
    const auto offset = sampleOffset(sample);
    for (uint32_t size : {offset - 1, offset, offset + 1, offset + 1023, offset + 1024, offset + 1025})
      sizes.push_back(size);
  }
  std::sort(sizes.begin(), sizes.end());
  sizes.erase(std::unique(sizes.begin(), sizes.end()), sizes.end());
  for (bool logging : {false, true}) {
    document_test::logs = logging;
    for (const std::string& path : {std::string("/book.epub"), std::string("/책/읽기 📖.epub"),
                                    std::string("/\xff.epub"), "/" + std::string(400, 'a') + ".epub"})
      for (uint32_t size : sizes) {
        const auto native = run(false, path, size, -1, -1);
        assert(native == run(true, path, size, -1, -1));
        assert(run(false, path, size, -1, -1, true) == run(true, path, size, -1, -1, true));
        cases += 2;
        ++healthyCases;
        // Negative SD reads must abort the native digest as well.
        if (size > 0) assert(run(false, path, size, -1, -1, false, 0).digest.empty());
        for (int sample = 0; sample < 12; ++sample)
          for (int fault = 0; fault < 4; ++fault) {
            const auto result = run(true, path, size, fault == 0 ? sample : -1, fault == 1 ? sample : -1, false,
                                    fault == 2 ? sample : -1, fault == 3 ? sample : -1);
            // Manual sync continues the sample plan after a bad seek or short read.
            auto sync = [&](bool rust) {
              return run(rust, path, size, fault == 0 ? sample : -1, fault == 1 ? sample : -1, false,
                         fault == 2 ? sample : -1, fault == 3 ? sample : -1, true);
            };
            assert(sync(true) == sync(false));
            if (sampleOffset(sample) < size) {
              assert(result.digest.empty());
              assert(std::count(result.trace.begin(), result.trace.end(), "size") == 1);
              assert(std::count(result.trace.begin(), result.trace.end(), "digest.finish") == 0);
              assert(result.trace[result.trace.size() - 2] == "close" && result.trace.back() == "destroy");
              assert(std::count_if(result.trace.begin(), result.trace.end(),
                                   [](const auto& step) { return step.starts_with("seek "); }) == sample + 1);
              ++rejectedCases;
            } else {
              assert(result == native);  // An offset at/beyond EOF is not a failed sample.
            }
            assert(run(true, path, size, -1, -1) == native);  // No failed ID is retained.
            cases += 2;
          }
      }
  }
  assert(run(true, "/empty", 0, -1, -1).digest == "d41d8cd98f00b204e9800998ecf8427e");

  // Real shipping flush_session owns the file/digest lifetime and reset order.
  for (size_t i = 0; i < sizeof(runtime); i += sizeof(trap))
    memcpy(reinterpret_cast<char*>(&runtime) + i, &trap, sizeof(trap));
  for (size_t i = 0; i < sizeof(resources); i += sizeof(trap))
    memcpy(reinterpret_cast<char*>(&resources) + i, &trap, sizeof(trap));
  runtime.model_lock = []() {
    assert(locks == 0 && liveCodecs == 0 && liveEventFiles == 0);
    ++locks;
    document_test::event("lock");
  };
  runtime.model_unlock = []() {
    assert(locks == 1);
    --locks;
    document_test::event("unlock");
  };
  leaves.subscribers = []() -> const XpPluginSubscriber* {
    document_test::event("subscribed");
    static XpPluginSubscriber table[XP_PLUGIN_MAX_EVENT_PLUGINS]{};
    table[0].name[0] = subscribed ? 's' : 0;
    table[0].mask = 1 << 2;  // reader.session in xp_plugin_contract.def.
    return table;
  };
  leaves.event_codec = eventCodec;
  leaves.event_append = eventAppend;
  const std::string sessionPath = "/session.epub";
  document_test::trace.clear();
  historyId = KOReaderDocumentId::calculateFromFilename(sessionPath);
  auto historyTrace = document_test::trace;
  // ReaderDocumentIo constructs a HalFile alongside its digest, even for a filename.
  historyTrace.insert(historyTrace.begin(), "construct");
  historyTrace.push_back("destroy");
  for (bool worthy : {false, true})
    for (bool subscriber : {false, true})
      for (bool failOpen : {false, true}) {
        auto expected = run(false, sessionPath, 16385, -1, -1, failOpen);
        document_test::trace.clear();
        document_test::sample = -1;
        document_test::offset = 0;
        subscribed = subscriber;
        emitted.clear();
        xp_app_test_document_session(&leaves, &runtime, &resources,
                                     {reinterpret_cast<const uint8_t*>(sessionPath.c_str()), sessionPath.size()},
                                     worthy, false);
        std::vector<std::string> trace{"lock", "unlock"};
        if (worthy) {
          trace.insert(trace.end(), historyTrace.begin(), historyTrace.end());
          trace.push_back("history");
          trace.push_back("subscribed");
        }
        if (worthy && subscriber) {
          trace.insert(trace.end(), expected.trace.begin(), expected.trace.end());
          if (!failOpen) {
            trace.insert(trace.end(),
                         {"subscribed", "codec.open", "emit " + expected.digest, "append.close", "codec.close"});
          }
        }
        trace.push_back("lock");
        trace.push_back("unlock");
        assert(document_test::trace == trace);
        assert(emitted == ((worthy && subscriber && !failOpen) ? expected.digest : ""));
      }
  book_fixture::install(leaves, resources);
  size_t sessionCases = 8;
  auto sessionCase = [&](uint32_t size, int sample, int fault) {
    document_test::logs = false;
    const auto healthy = run(false, sessionPath, size, -1, -1);
    run(true, sessionPath, size, fault == 0 ? sample : -1, fault == 1 ? sample : -1, false, fault == 2 ? sample : -1,
        fault == 3 ? sample : -1);
    document_test::trace.clear();
    document_test::sample = -1;
    document_test::offset = 0;
    subscribed = true;
    emitted.clear();
    const auto before = book_fixture::opened;
    xp_app_test_document_session(&leaves, &runtime, &resources,
                                 {reinterpret_cast<const uint8_t*>(sessionPath.c_str()), sessionPath.size()}, true,
                                 true);
    assert(std::count(document_test::trace.begin(), document_test::trace.end(), "history") == 1);
    assert(book_fixture::opened == before + 1 && book_fixture::closed == book_fixture::opened);
    assert(book_fixture::liveFiles == 0 && book_fixture::cacheLocks == 0);
    assert(liveCodecs == 0 && liveEventFiles == 0);
    const bool failed = sample >= 0 && sampleOffset(sample) < size;
    assert(emitted == (failed ? "" : healthy.digest));
    // Four lock pairs: attach, snapshot, one reset, and detach; no extra reset.
    assert(std::count(document_test::trace.begin(), document_test::trace.end(), "lock") == 4);
    assert(std::count(document_test::trace.begin(), document_test::trace.end(), "unlock") == 4);
    assert(document_test::trace[document_test::trace.size() - 2] == "lock");
    assert(document_test::trace.back() == "unlock");
    ++sessionCases;
  };
  for (int sample = 0; sample < 12; ++sample)
    for (int fault = 0; fault < 4; ++fault) {
      sessionCase(UINT32_MAX, sample, fault);
      sessionCase(UINT32_MAX, -1, -1);  // A fresh open retries after the fault clears.
    }
  for (uint32_t size : {0u, 1u, 1023u, 1024u, 1025u, 16385u}) sessionCase(size, -1, -1);
  manualSyncCases(leaves, runtime, resources);
  std::cout << cases << " differential/failure/recovery cases (" << healthyCases << " healthy boundaries, "
            << rejectedCases << " active read/seek faults) plus " << sessionCases << " shipping sessions PASS\n";
}
