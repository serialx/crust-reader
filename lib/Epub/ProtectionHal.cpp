// Native SD handles never cross the HAL by value. Rust owns the index, key
// and stream, and the legacy Epub virtual interface borrows that same code.
#include <Arduino.h>
#include <Epub/parsers/PackageParser.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <MemoryManager.h>
#include <TrustedTime.h>
#include <Util.h>
#include <WolfsslCrypto.h>
#include <ZipFile.h>
#include <esp_heap_caps.h>
#include <xp_ffi.h>

#include "BookKey.h"
#include "ReaderProtection.h"

namespace freeink::content {
namespace {
struct Book;
struct InstalledKey {
  uint8_t bytes[bookkey::MAX_KEY_LEN];
  size_t length;
};
struct EntryInfo {
  uint32_t size;
  bool encrypted;
};
extern "C" {
Book* xp_content_scan(void*, const char**, InstalledKey**);
void xp_content_drop(Book*);
EntryInfo xp_content_info(const Book*, XpAppText);
bool xp_content_stream(const Book*, void*, XpAppText, XpBookSink, void*);
}

XpAppText wirePath(const std::string& path) { return {reinterpret_cast<const uint8_t*>(path.data()), path.size()}; }

struct ReaderDecryptorFile {
  HalFile file;
  char local[16]{};
  std::unique_ptr<char[]> longer;

  bool remember(XpAppText path) {
    if (path.len >= sizeof(local)) {
      if (path.len == SIZE_MAX) return false;
      longer = makeUniqueNoThrow<char[]>(path.len + 1);
      if (!longer) return false;
    }
    memcpy(longer ? longer.get() : local, path.data, path.len);
    return true;
  }

  HalFile* prepare() {
    if (!file || !file.isOpen()) file = Storage.open(longer ? longer.get() : local, O_RDONLY);
    return file && file.isOpen() ? &file : nullptr;
  }
};

static_assert(sizeof(HalFile) <= (sizeof(uintptr_t) == 4 ? 3 : 8) * sizeof(uintptr_t));
static_assert(alignof(HalFile) <= alignof(uintptr_t));
}  // namespace

uint8_t readerProtectionIndex(void* storage, uint8_t stage, XpAppText path) {
  if (stage == 2) {
    auto* file = new (storage) HalFile();
    return Storage.openFileForRead("ZIP", reinterpret_cast<const char*>(path.data), *file);
  }
  static_cast<HalFile*>(storage)->~HalFile();
  return 0;
}

extern "C" uint64_t xp_content_hash(const uint8_t* bytes, size_t len) {
  return fnv1a64(reinterpret_cast<const char*>(bytes), len);
}
extern "C" bool xp_content_open(void* storage, const uint8_t* path) {
  auto* file = new (storage) HalFile(Storage.open(reinterpret_cast<const char*>(path), O_RDONLY));
  return *file && file->isOpen();
}
extern "C" void xp_content_close(void* storage) { static_cast<HalFile*>(storage)->~HalFile(); }
extern "C" void* xp_content_source(XpAppText path) {
  auto source = makeUniqueNoThrow<ReaderDecryptorFile>();
  if (!source || !source->remember(path)) return nullptr;
  return source.release();
}
extern "C" void xp_content_release(void* raw) { delete static_cast<ReaderDecryptorFile*>(raw); }
extern "C" void* xp_content_prepare(void* raw) { return static_cast<ReaderDecryptorFile*>(raw)->prepare(); }
extern "C" uint64_t xp_content_size64(void* file) { return static_cast<HalFile*>(file)->fileSize64(); }
extern "C" bool xp_content_read(void* raw, uint64_t offset, uint8_t* data, size_t length) {
  auto& file = *static_cast<HalFile*>(raw);
  return file && file.seek64(offset) && file.read(data, length) == static_cast<int32_t>(length);
}
extern "C" bool xp_content_decrypt(const uint8_t* key, bool wide, const uint8_t* iv, const uint8_t* input, size_t len,
                                   uint8_t* out) {
  static WolfsslCrypto crypto;
  return wide ? crypto.aes256CbcDecrypt(key, iv, input, len, out) : crypto.aes128CbcDecrypt(key, iv, input, len, out);
}
extern "C" void xp_content_failure(XpAppText path, const char* reason, bool missing) {
  [[maybe_unused]] const auto* name = reinterpret_cast<const char*>(path.data);
  LOG_ERR("CPRO", "Decrypt failed: %.*s (%s%s%.*s), free=%u max_block=%u", int(path.len), name, reason,
          missing ? ": " : "", missing ? int(path.len) : 0, name, static_cast<unsigned>(ESP.getFreeHeap()),
          static_cast<unsigned>(ESP.getMaxAllocHeap()));
}

namespace {
void reclaimContentCaches() {
  xp_book_reclaim_content(
      heap_caps_get_largest_free_block(MALLOC_CAP_8BIT), [] { freeink::MemoryManager::instance().clearCaches(); },
      []([[maybe_unused]] size_t before) {
        LOG_DBG("CPRO", "Cache reclaim: max_block=%u -> %u, free=%u", static_cast<unsigned>(before),
                static_cast<unsigned>(ESP.getMaxAllocHeap()), static_cast<unsigned>(ESP.getFreeHeap()));
      });
}

struct Release {
  void operator()(Book* book) const { xp_content_drop(book); }
};
using Owner = std::unique_ptr<Book, Release>;

class NativeDecryptor final : public ContentDecryptor {
  ReaderDecryptorFile source;
  Owner book;

 public:
  explicit NativeDecryptor(Owner&& book) : book(std::move(book)) {}
  bool remember(const std::string& path) { return source.remember(wirePath(path)); }
  bool isEncrypted(const std::string& name) const override {
    return xp_content_info(book.get(), wirePath(name)).encrypted;
  }
  size_t decryptedSize(const std::string& name) const override {
    return xp_content_info(book.get(), wirePath(name)).size;
  }
  bool decryptToSink(const std::string& name, ContentChunkSink sink, void* context) override {
    auto* file = source.prepare();
    if (!file) return false;
    reclaimContentCaches();
    struct Output {
      ContentChunkSink sink;
      void* context;
    } output{sink, context};
    return xp_content_stream(
        book.get(), file, wirePath(name),
        [](void* raw, const uint8_t* data, size_t length) -> uint8_t {
          auto& out = *static_cast<Output*>(raw);
          return out.sink && out.sink(out.context, data, length);
        },
        &output);
  }
};
}  // namespace

std::unique_ptr<ContentDecryptor> openProtectedBook(const std::string& epubPath, std::string& err) {
  err.clear();
  // Heap at open for crash reports: free vs largest block tells fragmentation
  // (largest collapses) from a leak.
  LOG_INF("CPRO", "open: free=%u max_block=%u", (unsigned)ESP.getFreeHeap(), (unsigned)ESP.getMaxAllocHeap());

  // The reader's ZIP lookup scans without retaining a directory index.
  size_t manifestSize = 0;
  if (!ZipFile(epubPath).getInflatedFileSize("META-INF/encryption.xml", &manifestSize)) return nullptr;
  {
    PackageParser manifest(XP_PKG_ENCRYPTION, "", 0, "");
    if (!manifest.setup() || !ZipFile(epubPath).readFileToStream("META-INF/encryption.xml", manifest, 512) ||
        !manifest.finish()) {
      LOG_ERR("CPRO", "Cannot read encryption manifest");
      err = "cannot read encryption manifest";
      return nullptr;
    }
    if (!manifest.needsProtectionCheck()) return nullptr;
  }

  reclaimContentCaches();
  auto file = Storage.open(epubPath.c_str(), O_RDONLY);
  const char* reason = "Cannot index protected container";
  InstalledKey* installed = nullptr;
  Owner book(file && file.isOpen() ? xp_content_scan(&file, &reason, &installed) : nullptr);
  if (!book) {
    if (!*reason) return nullptr;
    if (strcmp(reason, "Cannot index protected container") == 0) {
      LOG_ERR("CPRO", "Cannot index protected container");
      err = "cannot index protected content";
    } else if (strcmp(reason, "out of memory") == 0) {
      err = reason;
    } else {
      LOG_ERR("CPRO", "Manifest open failed: %s", reason);
      err = "cannot open protected content";
    }
    return nullptr;
  }
  uint8_t key[bookkey::MAX_KEY_LEN];
  int64_t expiresAt = 0;
  const size_t keyLen = bookkey::read(epubPath, key, &expiresAt);
  if (keyLen == 0) {
    err = "no content key for this book";
    return nullptr;
  }
  if (keyLen == 16 || keyLen == 32) {
    memcpy(installed->bytes, key, keyLen);
    installed->length = keyLen;
  }

  // Loan enforcement. The clock is a persisted monotonic floor (TrustedTime):
  // it can lag real time while the device sat powered off, but can never be
  // rolled back — staying offline delays the due date at most by the
  // powered-off gap, it does not suspend it. A book carrying a due date with
  // no trustworthy clock at all fails closed rather than open.
  // Exact err strings below are matched by the reader for the user message.
  enum class LoanStatus : uint32_t { Allowed, Unverified, Expired };
  switch (static_cast<LoanStatus>(xp_book_loan(expiresAt, nullptr, [](void*) { return trustedtime::trustedNow(); }))) {
    case LoanStatus::Allowed:
      break;
    case LoanStatus::Unverified:
      err = "loan date unverified";
      return nullptr;
    case LoanStatus::Expired:
      err = "access expired";
      return nullptr;
  }

  auto decryptor = makeUniqueNoThrow<NativeDecryptor>(std::move(book));
  if (!decryptor || !decryptor->remember(epubPath)) {
    err = "out of memory";
    return nullptr;
  }
  return decryptor;
}

}  // namespace freeink::content
