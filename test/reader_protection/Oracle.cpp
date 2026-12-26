#include <Arduino.h>
#include <BookKey.h>
#include <BuildScratch.h>
#include <ContentProtection.h>
#include <DeviceSecret.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <MemoryManager.h>
#include <ReaderProtection.h>
#include <TrustedTime.h>
#if __has_include(<sanitizer/allocator_interface.h>)
#include <sanitizer/allocator_interface.h>
#endif
#include <xp_epub_session.h>
#include <xp_source_cover.h>

#include <cstring>
#include <fstream>
#include <iterator>

#include "sync_roundtrip.h"

// Observe releases before the allocator takes ownership. This hook must not allocate.
namespace protection_test {
enum class Release { Book, Decryptor };
static Release releases[2];
static size_t count;
static void beginOwners() {
  assert(!liveBook && !liveDecryptor);
  count = 0;
}
static bool released(Release which) { return count && (releases[0] == which || (count == 2 && releases[1] == which)); }
static void checkOwners(bool facade = false) {
  assert(!liveBook && !liveDecryptor);
  if (facade && count == 2) assert(releases[0] == Release::Book && releases[1] == Release::Decryptor);
}
}  // namespace protection_test

static void recordRelease(const volatile void* ptr) {
  using namespace protection_test;
  if (!ptr) return;
  if (ptr == liveBook || ptr == liveDecryptor) {
    assert(count < 2);
    releases[count++] = ptr == liveBook ? Release::Book : Release::Decryptor;
    (ptr == liveBook ? liveBook : liveDecryptor) = nullptr;
  }
}

#if !__has_include(<sanitizer/allocator_interface.h>)
// GCC libasan exposes the free hook without compiler-rt's registration header.
extern "C" void __sanitizer_free_hook(const volatile void* ptr) { recordRelease(ptr); }
#endif

extern "C" void* xp_sync_book_test_open(const XpAppResources*, const XpEpubLeaves*, XpAppText, XpAppText,
                                        XpSyncBookView*);
extern "C" size_t cssTestAllocationAttempts();
struct ReadResult {
  size_t bookBytes;
  bool opened, streamed;
};
extern "C" ReadResult xp_app_test_protection_read(const XpAppResources*, const XpEpubLeaves*, XpAppText, XpAppText,
                                                  XpAppTextSink, XpBookSink, void*);
extern "C" bool xp_app_test_protection_cover(const XpAppResources*, const XpEpubLeaves*, XpAppText, XpAppText, bool*,
                                             XpBookSink, void*, XpSleepCover*);
static bool xp_app_test_home_cover(const XpAppResources* resources, const XpEpubLeaves* leaves, XpAppText path,
                                   XpAppText cache, bool* cached, XpBookSink sink, void* context) {
  return xp_app_test_protection_cover(resources, leaves, path, cache, cached, sink, context, nullptr);
}
static bool xp_app_test_sleep_cover(const XpAppResources* resources, const XpEpubLeaves* leaves, XpAppText path,
                                    XpAppText cache, void* context, XpSleepCover* cover) {
  return xp_app_test_protection_cover(resources, leaves, path, cache, nullptr, nullptr, context, cover);
}

namespace freeink::content {
std::unique_ptr<ContentDecryptor> legacyOpenProtectedBook(const std::string&, std::string&);
}
static std::string* extracted;
static int conversions;
static bool cachedCover;
static int sleepAttempts;
static bool sleepConversion;
static uint32_t expectedCodec = 1;
static XpSleepCover expectedSleep{true, false, false};
static bool* shortageFlag;
extern "C" const XpSourceCover XP_SOURCE_COVER{
    .init =
        [](void*, void* object, int32_t height, bool* oom, const XpSleepCover* sleep) {
          sleepConversion = sleep != nullptr;
          if (sleep) {
            assert(sleep->cropped == expectedSleep.cropped && sleep->original == expectedSleep.original &&
                   height == 0 && !oom);
            ++sleepAttempts;
          }
          extracted = static_cast<std::string*>(object);
          shortageFlag = oom;
        },
    .drop =
        [](void*) {
          extracted = nullptr;
          shortageFlag = nullptr;
        },
    .operation = [](void*, uint32_t op, uint32_t) -> uint8_t {
      return op != XP_BOOK_COVER_TARGET_EXISTS || cachedCover;
    },
    .log = [](void*, uint32_t, uint32_t) {},
    .open_extract = [](void*) { return true; },
    .write =
        [](void*, const uint8_t* bytes, size_t size) {
          extracted->append(reinterpret_cast<const char*>(bytes), size);
          return size;
        },
    .log_gif = [](void*, uint32_t) { std::abort(); },
    .close_extract =
        [](void*, bool flush) {
          assert(flush == (expectedCodec != 3));
          return true;
        },
    .begin =
        [](void*, void*, XpCoverCodec*, uint32_t kind, int32_t width, int32_t height, size_t) {
          if (sleepConversion) {
            assert(kind == expectedCodec && width == 0 && height == 0 && !shortageFlag);
            ++conversions;
            return false;
          }
          assert((shortageFlag != nullptr) == (conversions == 0));
          if (shortageFlag) *shortageFlag = true;
          ++conversions;
          return false;
        },
    .finish = [](void*, uint32_t, bool) { std::abort(); },
    .gif_limit = 8192,
    .uses_bands = [] { return conversions == 0; },
    .open_text = [](void*, const uint8_t*) -> bool { std::abort(); },
    .read_source = [](void*, uint8_t*, size_t) -> int32_t { std::abort(); },
    .write_target = [](void*, const uint8_t*, size_t) -> size_t { std::abort(); },
};
size_t rustAttempts = 0;
extern "C" size_t heap_caps_get_largest_free_block(uint32_t) { return protection_test::largest; }
XpAppText wire(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
std::string owned(XpAppText s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
const char* pathText(XpAppText s) { return reinterpret_cast<const char*>(s.data); }
[[noreturn]] void unused() { std::abort(); }
template <class T>
void poison(T& value) {
  static_assert(sizeof(T) % sizeof(void*) == 0);
  auto trap = &unused;
  for (size_t i = 0; i < sizeof(T); i += sizeof(trap)) memcpy(reinterpret_cast<char*>(&value) + i, &trap, sizeof(trap));
}
bool rejectSink = false;
XpEpubLeaves leaves;
XpAppResources resources;
void setup() {
  poison(leaves);
  poison(resources);
  xp_font_registry_init(&protection_test::fonts, &protection_test::generation, nullptr);
  resources.font_owner = &protection_test::fontSlot;
  resources.buffer_allocate = [](XpAppMemoryDomain, size_t size) {
    return protection_test::failBuffer() ? nullptr : static_cast<uint8_t*>(std::malloc(size));
  };
  resources.buffer_release = [](XpAppMemoryDomain, uint8_t* bytes) { std::free(bytes); };
  // ACTUAL_LEAVES
  leaves.protection_index = freeink::content::readerProtectionIndex;
  leaves.key_platform = bookkey::readerPlatform;
  leaves.heap_snapshot = [](XpEpubHeap* out) { *out = {ESP.getFreeHeap(), ESP.getMaxAllocHeap()}; };
  leaves.log_enabled = [](uint8_t) -> uint8_t { return 1; };
  leaves.log = [](uint8_t level, XpAppText origin, XpAppText text) {
    testLog(level == 0 ? "DBG" : level == 1 ? "ERR" : "INF", owned(origin).c_str(), "%.*s", int(text.len), text.data);
  };
  leaves.time_services = []() { return &protection_test::timeServices; };
  leaves.cache_lock = []() {};
  leaves.cache_unlock = []() {};
  leaves.scratch_claim = [](uint32_t) -> uint8_t* { return nullptr; };
  leaves.scratch_release = [](const uint8_t*) { std::abort(); };
  leaves.inflate_oom_log = [](XpAppText, uint32_t) { std::abort(); };
}
struct Result {
  std::vector<std::string> trace;
  std::string error, bytes;
  bool opened = false, streamed = false;
  size_t steps = 0;
  bool operator==(const Result&) const = default;
};
Result run(bool rust, const std::string& path, size_t fail, int keyKind, int64_t expiry, int64_t now,
           bool reader = false) {
  cssTestFailAllocation(SIZE_MAX);
  protection_test::failAt = 0;
  protection_test::steps = 0;
  std::remove((path + ".key").c_str());
  if (keyKind) {
    uint8_t key[16];
    for (size_t i = 0; i < 16; ++i) key[i] = uint8_t(i + (keyKind == 2 ? 31 : 0));
    assert(bookkey::write(path, key, 16, expiry));
    if (keyKind == 3) {
      std::fstream f(path + ".key", std::ios::in | std::ios::out | std::ios::binary);
      f.seekp(30);
      f.put('\xff');
    }
  }
  uint32_t handle = 0;
  XpHalSecretServices secret;
  auto* state = borrowDeviceSecret(&handle, &secret);
  *state = {};
  releaseDeviceSecret();
  protection_test::trace.clear();
  protection_test::steps = 0;
  protection_test::failAt = fail;
  protection_test::now = now;
  protection_test::bufferAttempts = 0;
  protection_test::beginOwners();
  Result result;
  protection_test::armRustFailure = rust;
  if (rust) {
    const auto read = xp_app_test_protection_read(
        &resources, &leaves, wire(path), reader ? wire(path + ".cache") : XpAppText{},
        [](void* raw, XpAppText text) -> uint8_t {
          static_cast<Result*>(raw)->error = owned(text);
          return 1;
        },
        [](void* raw, const uint8_t* bytes, size_t length) -> uint8_t {
          static_cast<Result*>(raw)->bytes.append(reinterpret_cast<const char*>(bytes), length);
          return !rejectSink;
        },
        &result);
    protection_test::bookBytes = read.bookBytes;
    result.opened = read.opened;
    result.streamed = read.streamed;
  } else {
    auto book = reader ? freeink::content::openProtectedBook(path, result.error)
                       : freeink::content::legacyOpenProtectedBook(path, result.error);
    result.opened = bool(book);
    if (book) {
      assert(book->isEncrypted("OPS/chapter.xhtml"));
      assert(book->decryptedSize("OPS/chapter.xhtml") > 0);
      result.streamed = book->decryptToSink(
          "OPS/chapter.xhtml",
          [](void* raw, const uint8_t* bytes, size_t length) {
            static_cast<Result*>(raw)->bytes.append(reinterpret_cast<const char*>(bytes), length);
            return !rejectSink;
          },
          &result);
    }
  }
  protection_test::checkOwners(!rust);
  rustAttempts = cssTestAllocationAttempts();
  cssTestFailAllocation(SIZE_MAX);
  result.trace = protection_test::trace;
  result.steps = protection_test::steps;
  return result;
}
void offsetOverflow(const std::string& root) {
  const std::string name = "META-INF/encryption.xml";
  auto put = [](std::vector<uint8_t>& data, size_t offset, uint32_t value, size_t width) {
    for (size_t i = 0; i < width; ++i) data.at(offset + i) = value >> (8 * i);
  };
  std::vector<uint8_t> local(30), central(46 + name.size()), end(22);
  put(local, 0, 0x04034b50, 4);
  put(local, 26, 0xffff, 2);
  put(local, 28, 0xffff, 2);
  put(central, 0, 0x02014b50, 4);
  put(central, 20, 1, 4);
  put(central, 24, 1, 4);
  put(central, 28, name.size(), 2);
  put(central, 42, 0xffff0000, 4);
  memcpy(central.data() + 46, name.data(), name.size());
  put(end, 0, 0x06054b50, 4);
  put(end, 8, 1, 2);
  put(end, 10, 1, 2);
  put(end, 12, central.size(), 4);
  put(end, 16, 0xffff8000, 4);
  protection_test::segments = {{0xffff0000, local}, {0xffff8000, central}, {0xffff8100, end}};
  const auto path = root + "/offset-overflow.epub";
  std::ofstream(path).close();
  const auto result = run(true, path, 0, 0, 0, 1800002000);
  assert(!result.opened && result.error == "cannot read encryption manifest");
  const uint64_t offset = uint64_t(0xffff0000) + 30 + 0xffff + 0xffff;
  assert(offset == 0x10001001c && uint32_t(offset) == 0x1001c);
  for (const auto& step : result.trace) assert(step != "seek " + path + " " + std::to_string(uint32_t(offset)));
  printf("Near-4-GiB local offset rejected before wrapped data seek; 120 bytes of fake segments\n");
}
void sleepCover(const std::string& path) {
  std::string bytes;
  for (int key : {0, 1}) {
    run(false, path, 0, key, 0, 1800002000);
    for (int failure : {0, 1, 2}) {
      for (bool hit : {false, true}) {
        protection_test::beginOwners();
        protection_test::allocationFailure = failure;
        cachedCover = hit;
        sleepAttempts = 0;
        XpSleepCover cover{true, false, false};
        const bool loaded =
            xp_app_test_sleep_cover(&resources, &leaves, wire(path), wire(path + ".cache"), &bytes, &cover);
        assert(loaded == (key && !failure));
        assert(sleepAttempts == int(loaded) && !extracted && bytes.empty());
        // An empty href only succeeds if the output already exists.
        assert(cover.generated == (loaded && hit));
        protection_test::checkOwners();
      }
    }
    protection_test::allocationFailure = 0;
    cachedCover = false;
  }
  // Fail the cache rebuild after opening protection, before any handoff.
  const auto exists = resources.path_exists;
  const auto write = leaves.file_open_write;
  resources.path_exists = [](XpAppText) -> uint8_t { return 1; };
  leaves.file_open_write = [](XpAppText, XpAppText) -> void* { return nullptr; };
  protection_test::beginOwners();
  sleepAttempts = 0;
  XpSleepCover cover{true, false, false};
  assert(!xp_app_test_sleep_cover(&resources, &leaves, wire(path), wire(path + ".missing"), &bytes, &cover));
  assert(!sleepAttempts && !cover.generated);
  protection_test::checkOwners();
  assert(protection_test::count == 2);
  resources.path_exists = exists;
  leaves.file_open_write = write;
  printf("Sleep converter releases protection before return on success, refusal and allocation failures\n");
}

#include "SleepLookup.h"

int main(int argc, char** argv) {
  assert(argc == 2);
#if __has_include(<sanitizer/allocator_interface.h>)
  assert(__sanitizer_install_malloc_and_free_hooks([](const volatile void*, size_t) {}, recordRelease));
#endif
  setup();
  std::string root = argv[1];
  assert(!run(true, root + "/plain.epub", 0, 0, 0, 1800002000).opened);
  assert(protection_test::bookBytes);
  for (auto name : {"stored.epub", "split-tag.epub", "long-comment.epub"}) {
    auto path = root + "/" + name;
    const auto baseline = run(false, path, 0, 1, 0, 1800002000);
    for (size_t fail = 0; fail <= baseline.steps; ++fail) {
      auto expected = run(false, path, fail, 1, 0, 1800002000);
      assert(expected == run(true, path, fail, 1, 0, 1800002000));
      assert(expected == run(false, path, fail, 1, 0, 1800002000, true));
    }
  }
  {
    auto path = root + "/many-entries.epub";
    auto expected = run(false, path, 0, 1, 0, 1800002000);
    assert(expected.opened && expected.streamed);
    assert(expected == run(true, path, 0, 1, 0, 1800002000));
    assert(expected == run(false, path, 0, 1, 0, 1800002000, true));
  }
  // Prove the generated cache is usable with the full reader owner.
  assert(run(true, root + "/plain.epub", 0, 0, 0, 1800002000, true).opened);
  size_t allocationCases = 0;
  for (const char* name : {"protected.epub", "plain-spine.epub"})
    for (bool reader : {false, true})
      for (int key : {0, 1}) {
        const std::string path = root + "/" + name;
        protection_test::allocationFailure = 3;
        auto wrapper = run(true, path, 0, key, 1800001000, 1800002000, reader);
        assert(!wrapper.opened && !wrapper.error.empty());
        assert(protection_test::allocationFailure == 0);
        const auto baseline = run(true, path, 0, key, 1800001000, 1800002000, reader);
        const size_t count = rustAttempts;
        assert(count > 0 && !baseline.opened && !baseline.error.empty());
        for (size_t fail = 0; fail < count; ++fail) {
          protection_test::rustFailure = fail;
          const auto result = run(true, path, 0, key, 1800001000, 1800002000, reader);
          assert(!result.opened && !result.error.empty());
          for (const auto& step : result.trace) assert(step.find("book.bin") == std::string::npos);
          ++allocationCases;
        }
        protection_test::rustFailure = SIZE_MAX;
      }
  printf(
      "%zu one-shot Rust allocation failures plus 8 wrapper failures refuse missing/expired keys before cache access\n",
      allocationCases);
  assert(run(true, root + "/plain-spine.epub", 0, 1, 0, 1800002000, true).opened);
  sleepCover(root + "/protected.epub");
  offsetOverflow(root);
  protection_test::bufferFailure = 1;
  const auto nativeEocd = run(false, root + "/protected.epub", 0, 0, 0, 1800002000);
  assert(!nativeEocd.opened && nativeEocd.error.empty());
  for (const char* name : {"protected.epub", "plain-spine.epub", "plain.epub"}) {
    const auto path = root + "/" + name;
    for (bool reader : {false, true}) {
      const auto refused = run(true, path, 0, 0, 0, 1800002000, reader);
      assert(protection_test::bufferAttempts == 1);
      assert(!refused.opened && !refused.streamed && refused.bytes.empty());
      assert(refused.error == "out of memory");
      assert(refused.trace.back() == "close " + path);
      for (const auto& step : refused.trace) assert(step.find(".cache") == std::string::npos);
      if (!reader && path == root + "/protected.epub") assert(refused.trace == nativeEocd.trace);
    }
  }
  protection_test::bufferFailure = 0;
  printf("EOCD allocation refusal stops the gate and reader before cache access\n");
  protection_test::shortRead = true;
  size_t shortCases = 0;
  for (int key : {0, 1}) {
    const auto path = root + "/protected.epub";
    const auto baseline = run(false, path, 0, key, 1800001000, 1800002000);
    for (size_t fail = 1; fail <= baseline.steps; ++fail) {
      const auto before = run(false, path, fail, key, 1800001000, 1800002000);
      const auto after = run(true, path, fail, key, 1800001000, 1800002000);
      assert(before == after);
      ++shortCases;
    }
  }
  protection_test::shortRead = false;
  printf("%zu paired short-read/physical failure cases retain native decisions and trace order\n", shortCases);
  size_t cases = 0;
  std::ifstream plaintext(root + "/chapter.xhtml", std::ios::binary);
  const std::string expected((std::istreambuf_iterator<char>(plaintext)), {});
  const auto path = root + "/protected.epub";
  for (int key : {0, 1}) {
    run(false, path, 0, key, 0, 1800002000);
    for (const std::string suffix : {".missing", ".cache", ".bad-lut", ".tail"}) {
      const bool warm = suffix == ".cache" || suffix == ".bad-lut";
      XpSyncBookView sync{};
      protection_test::beginOwners();
      auto* owner = xp_sync_book_test_open(&resources, &leaves, wire(path), wire(path + suffix), &sync);
      assert(bool(owner) == (warm && key));
      if (owner) {
        assert(owned(sync.title) == "Cached protected book" && owned(sync.author) == "Test");
        assert(sync.view.spine_count == 1 && sync.queries->cumulative(owner, 0) == expected.size());
        if (suffix == ".cache") checkSyncRoundTrip(owner);
        xp_sync_book_close(owner);
        assert(protection_test::released(protection_test::Release::Book));
      }
      protection_test::beginOwners();
      bool cached = false;
      std::string bytes;
      const bool opened = xp_app_test_home_cover(
          &resources, &leaves, wire(path), wire(path + suffix), &cached,
          [](void* raw, const uint8_t* data, size_t size) -> uint8_t {
            static_cast<std::string*>(raw)->append(reinterpret_cast<const char*>(data), size);
            return 1;
          },
          &bytes);
      assert(cached == (warm && key) && opened == bool(key));
      protection_test::checkOwners();
      if (!opened) continue;
      assert(bytes == expected + expected);
      assert(protection_test::released(protection_test::Release::Decryptor));
      assert(protection_test::released(protection_test::Release::Book));
    }
  }
  const auto covered = root + "/covered.epub";
  run(true, covered, 0, 1, 0, 1800002000, true);
  protection_test::beginOwners();
  bool cached = false;
  std::string bytes;
  assert(xp_app_test_home_cover(
      &resources, &leaves, wire(covered), wire(covered + ".cache"), &cached,
      [](void*, const uint8_t*, size_t) -> uint8_t { std::abort(); }, &bytes));
  assert(cached && conversions == 2 && bytes == expected + expected);
  assert(protection_test::released(protection_test::Release::Decryptor));
  protection_test::checkOwners();
  assert(protection_test::released(protection_test::Release::Book));
  // A cold sleep cover streams the decrypted image once. Decoder refusal must
  // release the protection loan without retrying or reporting a load error.
  bytes.clear();
  protection_test::beginOwners();
  XpSleepCover cover{true, false, false};
  assert(xp_app_test_sleep_cover(&resources, &leaves, wire(covered), wire(covered + ".cache"), &bytes, &cover));
  assert(!cover.generated && conversions == 3 && bytes == expected && !extracted);
  assert(protection_test::released(protection_test::Release::Decryptor));
  protection_test::checkOwners();
  assert(protection_test::released(protection_test::Release::Book));
  sleep_lookup::reflowable(covered, expected);
  for (auto name : {"/png.epub", "/gif.epub"}) {
    ++expectedCodec;
    assert(run(true, root + name, 0, 1, 0, 1800002000, true).opened);
    sleep_lookup::reflowable(root + name, expected);
  }
  sleep_lookup::reflowable(root + "/sleep.txt", "");
  sleep_lookup::xtc(root + "/synthetic.xtc");
  for (size_t largest : {size_t(100000), size_t(65535)})
    for (const char* name : {"protected.epub", "plain.epub", "unsupported.epub", "bad-xml.epub", "truncated.epub",
                             "corrupt-content.epub", "sample.txt"})
      for (int key : {0, 1, 2, 3})
        for (int64_t expiry : {int64_t(0), int64_t(1800003000), int64_t(1800001000)})
          for (int64_t now : {int64_t(0), int64_t(1800002000)}) {
            const std::string path = root + "/" + name;
            protection_test::largest = largest;
            rejectSink = false;
            protection_test::allocationFailure = 0;
            const auto baseline = run(false, path, 0, key, expiry, now);
            assert(baseline == run(false, path, 0, key, expiry, now, true));
            if (std::string(name) == "protected.epub" && key == 1 && (expiry == 0 || (now != 0 && expiry >= now))) {
              assert(baseline.opened && baseline.streamed && baseline.bytes == expected);
              auto planted = baseline;
              planted.bytes[0] ^= 1;
              assert(planted != baseline);
              planted = baseline;
              planted.trace.pop_back();
              assert(planted != baseline);
            }
            for (bool reject : {false, true})
              for (int allocation : {0, 1, 2})
                for (size_t fail = 0; fail <= (allocation ? 0 : baseline.steps); ++fail) {
                  rejectSink = reject;
                  protection_test::allocationFailure = allocation;
                  auto before = run(false, path, fail, key, expiry, now),
                       after = run(true, path, fail, key, expiry, now);
                  assert(before == run(false, path, fail, key, expiry, now, true));
                  ++cases;
                  if (before != after) {
                    fprintf(stderr, "Mismatch %s key=%d expiry=%lld now=%lld failure=%zu allocation=%d\n", name, key,
                            (long long)expiry, (long long)now, fail, allocation);
                    fprintf(stderr,
                            "before open=%d stream=%d error=%s steps=%zu; after open=%d stream=%d error=%s steps=%zu\n",
                            before.opened, before.streamed, before.error.c_str(), before.steps, after.opened,
                            after.streamed, after.error.c_str(), after.steps);
                    for (auto& row : before.trace) fprintf(stderr, "before %s\n", row.c_str());
                    for (auto& row : after.trace) fprintf(stderr, "after %s\n", row.c_str());
                    return 1;
                  }
                }
          }
  xp_font_registry_drop(&protection_test::fonts);
  printf("%zu differential protection cases: SD/crypto order, errors, lifetime and decrypted bytes match\n", cases);
}
