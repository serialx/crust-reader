// Run the actual virtual adapter against a script of synthetic service outcomes.
// No file, clock or credential store is opened by these doubles.
#include <ContentProtection.h>

#include <cassert>
#include <cstring>
#include <string_view>

namespace {
std::string events;
std::string_view fault;
bool step(const char* name) {
  events += name;
  events += ' ';
  return fault != name;
}

#define LOG_ERR(...)
#define LOG_INF(...)
#define LOG_DBG(...)
constexpr int MALLOC_CAP_8BIT = 0, O_RDONLY = 0, XP_PKG_ENCRYPTION = 0;
size_t heap_caps_get_largest_free_block(int) { return 0; }
void xp_book_reclaim_content(size_t, void (*clear)(), void (*)(size_t)) { clear(); }

struct PackageParser {
  PackageParser(int, const char*, int, const char*) {}
  ~PackageParser() { step("release-parser"); }
  bool setup() { return step("setup"); }
  bool finish() { return step("finish"); }
  bool needsProtectionCheck() { return step("protected"); }
};
struct ZipFile {
  explicit ZipFile(const std::string&) {}
  bool getInflatedFileSize(const char*, size_t*) { return step("probe"); }
  bool readFileToStream(const char*, PackageParser&, size_t) { return step("read"); }
};
struct File {
  explicit operator bool() const { return fault != "open"; }
  bool isOpen() const { return fault != "closed"; }
  ~File() { step("close"); }
};
struct {
  File open(const char*, int) {
    step("open");
    return {};
  }
} Storage;
struct ReaderDecryptorFile {
  ~ReaderDecryptorFile() { step("release-source"); }
  bool remember(std::string_view path) { return step("remember") && path == "book"; }
  void* prepare() { return step("prepare") ? this : nullptr; }
};
template <class T, class Arg>
std::unique_ptr<T> makeUniqueNoThrow(Arg&& arg) {
  return step("allocate") ? std::make_unique<T>(std::forward<Arg>(arg)) : nullptr;
}

struct Book {
} book;
struct InstalledKey {
  uint8_t bytes[32];
  size_t length;
} installed;
Book* xp_content_scan(void*, const char** error, InstalledKey** out) {
  if (!step("scan")) return nullptr;
  if (fault == "empty" || fault == "memory" || fault == "manifest") {
    *error = fault == "empty" ? "" : fault == "memory" ? "out of memory" : "unsupported";
    return nullptr;
  }
  installed = {};
  *out = &installed;
  return &book;
}
void xp_content_drop(Book* owner) {
  assert(owner == &book);
  step("drop");
}
namespace bookkey {
constexpr size_t MAX_KEY_LEN = 32;
size_t read(const std::string&, uint8_t* scratch, int64_t* expires) {
  *expires = 7;
  memset(scratch, 1, MAX_KEY_LEN);
  return step("key") ? (fault == "wide" ? 32 : 16) : 0;
}
}  // namespace bookkey
namespace trustedtime {
int64_t trustedNow() {
  step("clock");
  return 6;
}
}  // namespace trustedtime
int xp_book_loan(int64_t until, void* context, int64_t (*now)(void*)) {
  assert(installed.length == (fault == "wide" ? 32 : 16));
  for (size_t i = 0; i < installed.length; ++i) assert(installed.bytes[i] == 1);
  step("installed");
  assert(until == 7 && now(context) == 6);
  return fault == "unverified" ? 1 : fault == "expired" ? 2 : 0;
}
std::string_view wirePath(const std::string& path) { return path; }
struct Info {
  size_t size;
  bool encrypted;
};
Info xp_content_info(Book* owner, std::string_view path) {
  assert(owner == &book);
  return path == "entry" ? Info{12345, true} : Info{};
}
bool xp_content_stream(Book* owner, void* file, std::string_view name, uint8_t (*sink)(void*, const uint8_t*, size_t),
                       void* ctx) {
  assert(owner == &book && file && name == "entry");
  const uint8_t data[] = {1, 2};
  return step("stream") && sink(ctx, data, 2) && sink(ctx, data, 2);
}
}  // namespace
namespace freeink {
struct MemoryManager {
  static MemoryManager instance() { return {}; }
  void clearCaches() { step("reclaim"); }
};
}  // namespace freeink
namespace freeink::content {
#include "Facade.inc"
}  // namespace freeink::content

int main() {
  using freeink::content::openProtectedBook;
  const std::string probe = "probe setup read finish protected release-parser ";
  const auto index = probe + "reclaim open ";
  const auto scan = index + "scan ";
  const auto loan = scan + "key installed clock ";
  const auto release = std::string("drop close ");
  const auto check = [](const char* fail, const char* message, const std::string& expected) {
    fault = fail;
    events.clear();
    std::string error = "old";
    auto result = openProtectedBook("book", error);
    assert(!result && error == message && events == expected);
  };
  check("probe", "", "probe ");
  const char* bad = "cannot read encryption manifest";
  check("setup", bad, "probe setup release-parser ");
  check("read", bad, "probe setup read release-parser ");
  check("finish", bad, "probe setup read finish release-parser ");
  check("protected", "", probe);
  check("open", "cannot index protected content", index + "close ");
  check("closed", "cannot index protected content", index + "close ");
  check("scan", "cannot index protected content", scan + "close ");
  check("empty", "", scan + "close ");
  check("memory", "out of memory", scan + "close ");
  check("manifest", "cannot open protected content", scan + "close ");
  check("key", "no content key for this book", scan + "key " + release);
  check("unverified", "loan date unverified", loan + release);
  check("expired", "access expired", loan + release);
  check("allocate", "out of memory", loan + "allocate " + release);
  check("remember", "out of memory", loan + "allocate remember drop release-source close ");
  for (auto mode : {"wide", "prepare", "stream", "null", "stop", "success"}) {
    fault = mode;
    events.clear();
    std::string error = "old";
    auto reader = openProtectedBook("book", error);
    assert(reader && error.empty() && events == loan + "allocate remember close ");
    assert(reader->isEncrypted("entry") && !reader->isEncrypted("missing"));
    assert(reader->decryptedSize("entry") == 12345 && reader->decryptedSize("missing") == 0);
    events.clear();
    int calls = 0;
    freeink::content::ContentChunkSink sink = [](void* context, const uint8_t* bytes, size_t length) {
      assert(length == 2 && bytes[0] == 1 && bytes[1] == 2);
      ++*static_cast<int*>(context);
      step("sink");
      return fault != "stop";
    };
    bool ok = reader->decryptToSink("entry", fault == "null" ? nullptr : sink, &calls);
    reader.reset();
    assert(ok == (fault == "wide" || fault == "success"));
    assert(calls == (ok ? 2 : fault == "stop" ? 1 : 0));
    std::string expected = fault == "prepare" ? "prepare " : "prepare reclaim stream ";
    if (calls) expected += "sink ";
    if (calls == 2) expected += "sink ";
    assert(events == expected + "drop release-source ");
  }
}
