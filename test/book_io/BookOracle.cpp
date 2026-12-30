#include <Epub.h>
#include <HalStorage.h>

#include <cstdio>
#include <cstdlib>
#include <filesystem>
#include <fstream>

#include "../ForkCases.h"

namespace {
size_t bookAllocationAttempts = 0;
void* bookNothrowAllocate(size_t size, bool array) noexcept {
  const char* limit = std::getenv("BOOK_CPP_FAIL");
  const bool fail = limit && std::strtoull(limit, nullptr, 10) == ++bookAllocationAttempts;
  if (!limit) ++bookAllocationAttempts;
  printf("allocation %zu %zu %u%s\n", bookAllocationAttempts, size, array, fail ? " FAIL" : "");
  if (fail) return nullptr;
  try {
    return array ? ::operator new[](size) : ::operator new(size);
  } catch (...) {
    return nullptr;
  }
}
}  // namespace
void* operator new(size_t size, const std::nothrow_t&) noexcept { return bookNothrowAllocate(size, false); }
void* operator new[](size_t size, const std::nothrow_t&) noexcept { return bookNothrowAllocate(size, true); }

int cacheUpgrade() {
  namespace fs = std::filesystem;
  if (!fs::create_directory("migration-test")) return 5;
  fs::current_path("migration-test");
  const std::string book = "upgrade.epub";
  const auto legacy = "cache/epub_" + std::to_string(std::hash<std::string>{}(book));
  const auto current = legacy + "_4_123";
  for (int mode = 0; mode < 5; ++mode) {
    fs::remove_all("cache");
    fs::create_directories(legacy + "/sections");
    std::ofstream(book) << "book";
    std::ofstream(legacy + "/progress.bin") << "saved";
    std::ofstream(legacy + "/sections/1") << "stale";
    if (mode == 1) fs::remove(book);
    if (mode == 2) fs::create_directories(current);
    if (mode == 2) std::ofstream(current + "/progress.bin") << "new";
    if (mode == 3) HalFileTest::failRename = true;
    if (mode == 4) setenv("BOOK_REMOVE_FAIL", "1", 1);
    const auto selected = Epub(book, "cache").getCachePath();
    const bool fallback = mode == 1 || mode == 3 || mode == 4;
    if (selected != (fallback ? legacy : current)) return 1;
    std::string progress;
    std::ifstream(selected + "/progress.bin") >> progress;
    if (progress != (mode == 2 ? "new" : "saved")) return 2;
    if (fs::exists(legacy) != (mode != 0) || fs::exists(current + "/sections")) return 3;
    if (mode == 2 && !fs::exists(legacy + "/progress.bin")) return 4;
    HalFileTest::failRename = false;
    unsetenv("BOOK_REMOVE_FAIL");
  }
  return 0;
}

int main(int argc, char** argv) {
  forkCases(argc, argv);
  if (argc == 2 && std::string(argv[1]) == "--upgrade") return cacheUpgrade();
  if (argc != 3) return 2;
  if (const char* heap = std::getenv("BOOK_FREE_HEAP")) ESP.freeHeap = std::strtoul(heap, nullptr, 10);

  std::filesystem::create_directories("cache");
  Epub epub(argv[1], "cache");
  // Cache identification has its own failure matrix. Keep the older load
  // campaign indexed from the first operation after construction.
  BookFault::step = 0;
  BookFault::failAt = std::strtoull(argv[2], nullptr, 10);
  const auto getters = [&] {
    if (!std::getenv("BOOK_RESIDUAL_GETTERS")) return;
    printf("getters metadata %s|%s|%s\n", epub.getTitle().c_str(), epub.getAuthor().c_str(),
           epub.getLanguage().c_str());
    for (int index : {-2, -1, 0, 1, 2, 3})
      printf("getters index %d %zu %d %d\n", index, epub.getCumulativeSpineItemSize(index),
             epub.getSpineIndexForTocIndex(index), epub.getTocIndexForSpineIndex(index));
    for (size_t size : {size_t(0), size_t(1), epub.getBookSize(), SIZE_MAX})
      printf("getters size %zu %d\n", size, epub.getSpineIndexForSize(size));
    for (const char* path :
         {"", "#anchor", "a.xhtml", "OPS/a.xhtml#one", "different/a.xhtml", "OPS/a%2Exhtml", "absent.xhtml"})
      printf("getters href %s %d\n", path, epub.resolveHrefToSpineIndex(path));
    printf("getters text %d\n", epub.getSpineIndexForTextReference());
  };
  getters();
  const bool loaded = epub.load();
  getters();
  printf("result %u %d %d %zu\n", loaded, epub.getSpineItemsCount(), epub.getTocItemsCount(), epub.getBookSize());
  if (loaded) {
    printf("metadata %s|%s|%s\n", epub.getTitle().c_str(), epub.getAuthor().c_str(), epub.getLanguage().c_str());
    for (int i = -1; i <= epub.getSpineItemsCount(); ++i) {
      auto item = epub.getSpineItem(i);
      printf("spine %d %s %u %d %.9g\n", i, item.href.c_str(), item.cumulativeSize, item.tocIndex,
             epub.calculateProgress(i, 0.5f));
    }
    for (int i = -1; i <= epub.getTocItemsCount(); ++i) {
      auto item = epub.getTocItem(i);
      printf("toc %d %s|%s|%s %u %d\n", i, item.title.c_str(), item.href.c_str(), item.anchor.c_str(), item.level,
             item.spineIndex);
    }
  }
  std::string title, author;
  const bool metadata = epub.loadMetadata(title, author);
  printf("metadata-only %u %s|%s\n", metadata, title.c_str(), author.c_str());
  Epub::SyncMetadata sync;
  const bool synced = epub.loadSyncMetadata(sync);
  printf("sync %u %s|%s|%s %.9g\n", synced, sync.isbn.c_str(), sync.asin.c_str(), sync.series.c_str(),
         sync.seriesIndex.value_or(-9999));
  printf("warm %u\n", epub.load(false, false));
  printf("skip-css %u\n", epub.load(false, true));
  if (epub.getCssParser()) epub.getCssParser()->deleteCache();
  printf("rebuild-css %u\n", epub.load(false, false));
  printf("cover %u\n", epub.generateCoverBmp());
  printf("cover-cropped %u\n", epub.generateCoverBmp(true, true));
  printf("thumb %u\n", epub.generateThumbBmp(120));
  printf("source-thumb %u\n", epub.generateThumbBmpFromSource(240));
  printf("cover-warm %u\n", epub.generateCoverBmp());
  for (const std::string href : {"", "secret"}) {
    for (bool trailing : {false, true}) {
      size_t size = 12345;
      uint8_t* bytes = epub.readItemContentsToBytes(href, &size, trailing);
      printf("bytes %s %u %u %zu", href.c_str(), trailing, bytes != nullptr, size);
      if (bytes)
        for (size_t i = 0; i < size + trailing; ++i) printf(" %02x", bytes[i]);
      puts("");
      free(bytes);
    }
    struct ShortWriter : Print {
      size_t used = 0;
      size_t write(uint8_t) override { return used++ < 5 ? 1 : 0; }
    } writer;
    printf("stream %s %u\n", href.c_str(), epub.readItemContentsToStream(href, writer, 1024, true));
  }
  printf("extract-secret %u\n", epub.extractItemToFile("secret", "cache/secret.out"));
  printf("protection-error %s\n", epub.getProtectionError().c_str());
  if (std::getenv("BOOK_CLEAR_CACHE")) {
    printf("clear-cache %u\n", epub.clearCache());
    printf("clear-cache-again %u\n", epub.clearCache());
    epub.setupCacheDir();
    printf("clear-recreated-cache %u\n", epub.clearCache());
  }
  printf("allocations %zu\n", bookAllocationAttempts);
  printf("steps %zu\n", BookFault::step);
}
