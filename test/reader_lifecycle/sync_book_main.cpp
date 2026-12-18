#include <Epub/BookMetadataCache.h>
#include <Epub/css/CssParser.h>
#include <Epub/parsers/PackageParser.h>
#include <Txt.h>
#include <Utf8.h>
#include <xp_ui_koreader.h>

#include <optional>

#include "sync_roundtrip.h"
// COMMON_ITEM_COMPOSITION
// SYNC_METADATA
// ACTUAL_LOAD_METHODS

static void checkUploadMetadata(Epub& epub, void* book) {
  struct Context {
    void* book;
    Epub::SyncMetadata result{};
    bool copied = false, finished = false;
  };
  for (size_t failure = 0, steps = 0; failure <= steps; ++failure) {
    Context context{book};
    XpKoOptions options{};
    options.metadata = options.extended = 1;
    const XpKoServices services{&context, nullptr};
    const XpKoUpload upload{.path = {reinterpret_cast<const uint8_t*>(epub.filepath.data()), epub.filepath.size()},
                            .write =
                                [](void* raw, const XpSyncRich*, const XpSyncSpan* filename) {
                                  assert(filename);
                                  return static_cast<Context*>(raw)->book;
                                },
                            .extended =
                                [](void* raw, const XpKoMetadata* fields) {
                                  auto& c = *static_cast<Context*>(raw);
                                  assert(!c.finished);
                                  if (!fields) return;
                                  const auto copy = [](XpSyncSpan s) {
                                    return std::string(reinterpret_cast<const char*>(s.data), s.len);
                                  };
                                  c.copied = true;
                                  c.result.isbn = copy(fields->isbn);
                                  c.result.asin = copy(fields->asin);
                                  c.result.series = copy(fields->series);
                                  if (fields->has_index) c.result.seriesIndex = fields->index;
                                },
                            .sidecar = [](void* raw) { static_cast<Context*>(raw)->finished = true; }};
    Epub::SyncMetadata old;
    BookFault::failAt = failure;
    BookFault::step = 0;
    puts("reference");
    const bool loaded = epub.loadSyncMetadata(old);
    if (!failure) {
      steps = BookFault::step;
      if (epub.filepath.ends_with(".epub")) {
        assert(old.isbn == "9781234567897" && old.asin == "B000123456");
        assert(loaded && old.series == "Série" && old.seriesIndex == 2.5f);
      } else {
        assert(!loaded);
      }
    }
    puts("candidate");
    BookFault::step = 0;
    xp_ui_koreader_upload(&options, &services, &upload);
    puts("end");
    assert(loaded == context.copied && context.finished);
    assert(old.isbn == context.result.isbn && old.asin == context.result.asin && old.series == context.result.series &&
           old.seriesIndex == context.result.seriesIndex);
  }
  BookFault::failAt = 0;
}
extern "C" void* xp_sync_book_test_open(const XpAppResources*, const XpEpubLeaves*, XpAppText, XpAppText,
                                        XpSyncBookView*);
extern "C" size_t xp_test_live_allocations();

int main(int argc, char** argv) {
  assert(argc == 3);
  const std::string path = argv[2], cache = "cache";
  const bool mapping = std::string(argv[1]) == "mapping";
  const bool upload = std::string(argv[1]) == "upload";
  const bool sync = mapping || upload || std::string(argv[1]) == "sync";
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
        if (mapping) checkSyncRoundTrip(book);
        if (upload) checkUploadMetadata(epub, book);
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
