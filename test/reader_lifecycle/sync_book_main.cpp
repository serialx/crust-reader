#include <Epub/BookMetadataCache.h>
#include <Epub/css/CssParser.h>
#include <Epub/parsers/PackageParser.h>
#include <Txt.h>
#include <Utf8.h>

#include <optional>
// COMMON_ITEM_COMPOSITION
// ACTUAL_LOAD_METHODS
extern "C" void* xp_sync_book_test_open(const XpAppResources*, const XpEpubLeaves*, XpAppText, XpAppText,
                                        XpSyncBookView*);
extern "C" size_t xp_test_live_allocations();

int main(int argc, char** argv) {
  assert(argc == 3);
  const std::string path = argv[2], cache = "cache";
  const bool sync = std::string(argv[1]) == "sync";
  {
    Epub epub;
    epub.filepath = path;
    epub.cachePath = cache;
    epub.setupCacheDir();
    if (sync) {
      XpSyncBookView view{};
      auto* book = xp_sync_book_test_open(&resources, &leaves, text(path), text(cache), &view);
      printf("result %d\n", book != nullptr);
      if (book) {
        printf("metadata %.*s %.*s %d %d\n", int(view.title.len), view.title.data, int(view.author.len),
               view.author.data, view.view.spine_count, view.view.toc_count);
        xp_sync_book_close(book);
      }
    } else {
      const bool loaded = epub.load(std::string(argv[1]) == "seed", true);
      printf("result %d\n", loaded);
      if (loaded) {
        const auto& meta = epub.bookMetadataCache->coreMetadata;
        printf("metadata %s %s %d %d\n", meta.title.c_str(), meta.author.c_str(),
               epub.bookMetadataCache->getSpineCount(), epub.bookMetadataCache->getTocCount());
      }
    }
  }
  assert(xp_test_live_allocations() == 0 && nativeBuffers.empty());
}
