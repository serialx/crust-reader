#include "Epub/parsers/PackageParser.h"
// SD/HAL binding for the content-protection read path.
//
// The ContentProtection SDK lib is storage-agnostic (it works against a
// ByteSource). This file is the firmware-side glue that backs that seam with
// the device's SD storage through a HalStorage-backed ByteSource, reader
// primitives and the native openProtectedBook() gate. The content key
// comes from its device-wrapped "<book>.key" (BookKey.h), written when the
// book was fulfilled; the reader carries no rights or account scheme.

#include <Arduino.h>
#include <ByteSource.h>
#include <ContentProtection.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <MemoryManager.h>
#include <ProtectedBook.h>
#include <TrustedTime.h>
#include <WolfsslCrypto.h>
#include <Zip.h>
#include <ZipFile.h>
#include <esp_heap_caps.h>
#include <xp_ffi.h>

#include "BookKey.h"
#include "ReaderProtection.h"

namespace freeink {
namespace content {

namespace {

// One shared crypto backend for the whole read path.
WolfsslCrypto& crypto() {
  static WolfsslCrypto instance;
  return instance;
}

void reclaimContentCaches() {
  xp_book_reclaim_content(
      heap_caps_get_largest_free_block(MALLOC_CAP_8BIT), [] { freeink::MemoryManager::instance().clearCaches(); },
      []([[maybe_unused]] size_t before) {
        LOG_DBG("CPRO", "Cache reclaim: max_block=%u -> %u, free=%u", static_cast<unsigned>(before),
                static_cast<unsigned>(ESP.getMaxAllocHeap()), static_cast<unsigned>(ESP.getFreeHeap()));
      });
}

// ByteSource over an SD file (read-only). One open handle per instance.
class SdByteSource : public ByteSource {
 public:
  explicit SdByteSource(std::string path) : path_(std::move(path)) {}
  const std::string& path() const { return path_; }
  bool open() {
    file_ = Storage.open(path_.c_str(), O_RDONLY);
    return file_ && file_.isOpen();
  }
  // Open once, then reuse across reads — decrypting a book faults many entries.
  bool ensureOpen() { return (file_ && file_.isOpen()) || open(); }
  int32_t readAt(uint64_t offset, void* dst, uint32_t len) override {
    if (!file_ || !file_.seek64(offset)) return -1;
    return file_.read(dst, len);
  }
  uint64_t size() const override { return file_ ? file_.fileSize64() : 0; }

 private:
  std::string path_;
  mutable HalFile file_;
};

// The SDK book must be destroyed before its SD source.
class ProtectedContent {
 public:
  ProtectedContent(std::string&& epubPath, std::unique_ptr<ProtectedBook>&& book)
      : source_(std::move(epubPath)), book_(std::move(book)) {}

  bool isEncrypted(const std::string& itemPath) const { return book_->isEncrypted(itemPath); }
  size_t decryptedSize(const std::string& itemPath) const { return book_->decryptedSize(itemPath); }
  bool prepare() { return source_.ensureOpen(); }
  bool streamMemoryFailure() const {
    // The pinned SDK initializes raw miniz with a valid stream and fixed window bits.
    const auto& error = book_->lastError();
    return error == "inflate setup failed" || error == "insufficient memory for content stream";
  }
  bool readPrepared(const std::string& itemPath, ContentChunkSink sink, void* context) {
    if (!book_->decryptEntryToSink(source_, crypto(), itemPath, sink, context)) {
      LOG_ERR("CPRO", "Decrypt failed: %s (%s), free=%u max_block=%u", itemPath.c_str(), book_->lastError().c_str(),
              static_cast<unsigned>(ESP.getFreeHeap()), static_cast<unsigned>(ESP.getMaxAllocHeap()));
      return false;
    }
    return true;
  }

 private:
  SdByteSource source_;
  std::unique_ptr<ProtectedBook> book_;
};

// Only native EPUB callers need virtual streaming and native cache reclaim.
class ProtectedBookDecryptor : public ContentDecryptor {
 public:
  explicit ProtectedBookDecryptor(ProtectedContent&& opened) : content(std::move(opened)) {}
  ProtectedBookDecryptor(std::string epubPath, std::unique_ptr<ProtectedBook> book)
      : content(std::move(epubPath), std::move(book)) {}

  bool isEncrypted(const std::string& itemPath) const override { return content.isEncrypted(itemPath); }
  size_t decryptedSize(const std::string& itemPath) const override { return content.decryptedSize(itemPath); }
  bool decryptToSink(const std::string& itemPath, ContentChunkSink sink, void* context) override {
    if (!content.prepare()) return false;
    reclaimContentCaches();
    return content.readPrepared(itemPath, sink, context);
  }

 private:
  ProtectedContent content;
};

struct ReaderDecryptor {
  // Keep the same allocation request and failure threshold as the virtual adapter.
  uintptr_t reserved = 0;
  ProtectedContent content;

  ReaderDecryptor(std::string epubPath, std::unique_ptr<ProtectedBook> book)
      : content(std::move(epubPath), std::move(book)) {}
};
static_assert(sizeof(ReaderDecryptor) == sizeof(ProtectedBookDecryptor));

struct ReaderIndex {
  SdByteSource source;
  ZipScan scan;
  std::unique_ptr<ProtectedBook> book;
};
static_assert(sizeof(HalFile) <= (sizeof(uintptr_t) == 4 ? 3 : 8) * sizeof(uintptr_t));
static_assert(alignof(HalFile) <= alignof(uintptr_t));
static_assert(sizeof(ReaderIndex) <= 24 * sizeof(uintptr_t));
static_assert(alignof(ReaderIndex) <= alignof(uintptr_t));
static_assert(sizeof(std::string) <= 6 * sizeof(uintptr_t));
static_assert(alignof(std::string) <= alignof(uintptr_t));

}  // namespace

uint8_t readerProtectionIndex(void* storage, uint8_t stage, XpAppText path) {
  switch (static_cast<IndexStage>(stage)) {
    case IndexStage::Construct:
      new (storage) ReaderIndex{SdByteSource(std::string(reinterpret_cast<const char*>(path.data), path.len)), {}, {}};
      return 0;
    case IndexStage::ProbeOpen: {
      auto* file = new (storage) HalFile();
      return Storage.openFileForRead("ZIP", reinterpret_cast<const char*>(path.data), *file);
    }
    case IndexStage::ProbeClose:
      static_cast<HalFile*>(storage)->~HalFile();
      return 0;
    case IndexStage::Scan:
      break;
  }
  auto& index = *static_cast<ReaderIndex*>(storage);
  if (!index.source.open() || !index.scan.open(index.source)) {
    LOG_ERR("CPRO", "Cannot index protected container");
    return 0;
  }
  index.book = makeUniqueNoThrow<ProtectedBook>();
  if (!index.book) return 2;
  if (!index.book->openFromScan(index.source, std::move(index.scan))) {
    LOG_ERR("CPRO", "Manifest open failed: %s", index.book->lastError().c_str());
    return 3;
  }
  return index.book->isProtected() ? 1 : 4;
}

void* readerProtectionFinish(void* storage, uint8_t stage, const uint8_t* key, size_t length) {
  auto& index = *static_cast<ReaderIndex*>(storage);
  ReaderDecryptor* result = nullptr;
  switch (static_cast<FinishStage>(stage)) {
    case FinishStage::InstallKey:
      index.book->setContentKey(key, length);
      return nullptr;
    case FinishStage::Take:
      result = makeUniqueNoThrow<ReaderDecryptor>(index.source.path(), std::move(index.book)).release();
      break;
    case FinishStage::Discard:
      break;
  }
  index.~ReaderIndex();
  return result;
}

std::unique_ptr<ContentDecryptor> takeReaderProtection(void* handle) {
  if (!handle) return nullptr;
  // Sleep hands the opened SDK book to the native cover converter. Reuse the
  // equally sized reader allocation so the handoff cannot fail or reopen it.
  static_assert(alignof(ReaderDecryptor) == alignof(ProtectedBookDecryptor));
  auto* reader = static_cast<ReaderDecryptor*>(handle);
  auto opened = std::move(reader->content);
  reader->~ReaderDecryptor();
  return std::unique_ptr<ContentDecryptor>(new (handle) ProtectedBookDecryptor(std::move(opened)));
}

void readerProtectionClose(void* handle) { delete static_cast<ReaderDecryptor*>(handle); }

bool readerProtectionEncrypted(void* handle, const std::string& path) {
  return static_cast<ReaderDecryptor*>(handle)->content.isEncrypted(path);
}

size_t readerProtectionSize(void* handle, const std::string& path) {
  return static_cast<ReaderDecryptor*>(handle)->content.decryptedSize(path);
}

uint8_t readerProtectionStream(void* handle, void* storage, uint8_t stage, XpAppText path, XpBookSink sink,
                               void* context) {
  auto& book = static_cast<ReaderDecryptor*>(handle)->content;
  auto* item = static_cast<std::string*>(storage);
  switch (static_cast<StreamStage>(stage)) {
    case StreamStage::Prepare:
      new (item) std::string(reinterpret_cast<const char*>(path.data), path.len);
      if (book.prepare()) return 1;
      item->~basic_string();
      return 0;
    case StreamStage::Read:
      break;
  }
  struct Output {
    XpBookSink sink;
    void* context;
  } output{sink, context};
  const bool result = book.readPrepared(
      *item,
      [](void* raw, const uint8_t* bytes, size_t size) {
        auto& out = *static_cast<Output*>(raw);
        return out.sink(out.context, bytes, size) != 0;
      },
      &output);
  item->~basic_string();
  if (result) return 1;
  return book.streamMemoryFailure() ? 2 : 0;
}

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

  SdByteSource source(epubPath);
  reclaimContentCaches();
  ZipScan scan;
  if (!source.open() || !scan.open(source)) {
    LOG_ERR("CPRO", "Cannot index protected container");
    err = "cannot index protected content";
    return nullptr;
  }

  auto book = makeUniqueNoThrow<ProtectedBook>();
  if (!book) {
    err = "out of memory";
    return nullptr;
  }
  if (!book->openFromScan(source, std::move(scan))) {
    LOG_ERR("CPRO", "Manifest open failed: %s", book->lastError().c_str());
    err = "cannot open protected content";
    return nullptr;
  }
  // An encryption manifest containing only font obfuscation does not require
  // this read path; let the reader open it normally.
  if (!book->isProtected()) return nullptr;

  uint8_t key[bookkey::MAX_KEY_LEN];
  int64_t expiresAt = 0;
  const size_t keyLen = bookkey::read(epubPath, key, &expiresAt);
  if (keyLen == 0) {
    err = "no content key for this book";
    return nullptr;
  }
  book->setContentKey(key, keyLen);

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

  auto decryptor = makeUniqueNoThrow<ProtectedBookDecryptor>(epubPath, std::move(book));
  if (!decryptor) err = "out of memory";
  return decryptor;
}

}  // namespace content
}  // namespace freeink
