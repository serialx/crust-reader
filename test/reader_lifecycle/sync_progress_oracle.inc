#include <SyncBridge.h>
#include <xp_sleep_sync.h>

#include "activities/reader/ProgressFile.h"

extern "C" uint32_t xp_test_koreader_resolve(const XpKoProgress*, void*, float, uint8_t, const XpAppRuntime*,
                                             const XpEpubLeaves*);

extern "C" void xp_test_koreader_save(const XpKoServices*, XpSyncSpan, const XpSyncPosition*, const XpEpubLeaves*);

extern "C" bool xp_test_sleep_map(void*, const XpSleepSync*, const XpSleepSnapshot*);

static void checkSleepMapping(void* book, const std::shared_ptr<Epub>& epub) {
  static XpSleepSnapshot input{};
  static SavedProgressPosition expected;
  static int writes;
  const std::string path = "/books/chapter.epub";
  input.path = syncSpan(path);
  const XpSleepSync sink{
      .stage = [](bool) { std::abort(); },
      .options = [](XpSleepSnapshot*) { std::abort(); },
      .write =
          [](XpSyncSpan xpath, float percentage, const XpSyncRich* rich, const XpSyncSpan* filename, XpSyncSpan title,
             XpSyncSpan author) {
            assert(++writes == 1);
            assert(expected.xpath == std::string_view(reinterpret_cast<const char*>(xpath.data), xpath.len));
            assert(expected.percentage == percentage);
            assert(bool(rich) == input.rich && bool(filename) == input.metadata);
            if (rich) {
              assert(rich->pct == uint32_t(percentage * 1000000.0f + 0.5f));
              assert(rich->spine == 0 && rich->page == input.local.page);
              assert(rich->pages == (input.local.pages ? input.local.pages : 1));
              assert(rich->has_paragraph == input.local.has_paragraph && rich->paragraph == input.local.paragraph);
            }
            assert(std::string_view(reinterpret_cast<const char*>(title.data), title.len) == "Title");
            assert(std::string_view(reinterpret_cast<const char*>(author.data), author.len) == "Author");
            if (filename)
              assert(std::string_view(reinterpret_cast<const char*>(filename->data), filename->len) == "chapter.epub");
          },
      .extended = [](const XpKoMetadata*) { std::abort(); },
      .sidecar =
          [](const char* file, size_t cap) {
            assert(++writes == 2 && std::string_view(file) == "/books/chapter.epub.meta.json" && cap == 2048);
          },
      .failed = [] { std::abort(); },
      .filename = []() -> bool { std::abort(); },
      .document = [](XpSleepUpload*, XpSyncSpan, XpSyncLoan*) -> void* { std::abort(); },
      .clippings = []() -> bool { std::abort(); },
      .clip_open = [](void*, const void*) -> const XpClippingTransport* { std::abort(); },
      .clip_close = [](void*) { std::abort(); }};
  // Fail the first size-window seek on both paths. Prime the shared window
  // before comparing the remaining mappings on the same cache-only book.
  for (int mode = -1; mode < 4; ++mode) {
    if (mode == 0) assert(epub->getCumulativeSpineItemSize(0));
    BookFault::failAt = mode < 0 ? 1 : 0;
    input.local = {};
    input.local.pages = mode ? 12 : 0;
    input.local.page = mode ? 3 : 0;
    input.local.has_offset = mode == 1;
    input.local.offset = 10;
    input.local.has_paragraph = mode == 2;
    input.local.paragraph = 2;
    input.metadata = mode > 1;
    input.rich = mode != 1;
    writes = 0;
    puts("sync-reference");
    BookFault::step = 0;
    expected = ProgressMapper::toSavedProgress(epub, syncPosition(input.local));
    puts("sync-candidate");
    BookFault::step = 0;
    assert(xp_test_sleep_map(book, &sink, &input));
    puts("sync-end");
    assert(writes == 1 + input.metadata);
  }
}

static void checkSyncMapping(void* sync, const std::shared_ptr<Epub>& epub, const SavedProgressPosition& saved) {
  checkSleepMapping(sync, epub);
  static bool locked = false;
  static const auto runtime = [] {
    auto rt = unexpectedAppRuntime();
    rt.render_lock = []() -> void* {
      assert(!locked);
      locked = true;
      return &locked;
    };
    rt.render_unlock = [](void* token) {
      assert(locked && token == &locked && !driverRenderer.loanDepth);
      locked = false;
    };
    return rt;
  }();
  struct Context {
    XpKoRecords rows;
    XpSyncPosition result{};
    bool selected = false;
  };
  const XpKoProgress progress{{.write = [](void*, const XpSyncRich*, const XpSyncSpan*) -> void* { return nullptr; },
                               .extended = [](void*, const XpKoMetadata*) { std::abort(); },
                               .sidecar = [](void*) { std::abort(); }},
                              [](void* raw, uint8_t, XpKoRecords* rows) {
                                assert(locked && driverRenderer.loanDepth == 1);
                                *rows = static_cast<Context*>(raw)->rows;
                              },
                              [](void* raw, uint8_t compared, uint8_t alternate, const XpSyncPosition* position) {
                                assert(locked && driverRenderer.loanDepth == 1 && (compared || !alternate));
                                auto& context = *static_cast<Context*>(raw);
                                context.selected = alternate;
                                context.result = *position;
                              }};
  const auto map = [&](const SavedProgressPosition& pos, const KOReaderRichPosition* rich) {
    auto p = ProgressMapper::toCrossPoint(epub, pos, driverRenderer, 0, 12);
    if (!p.hasVisibleTextOffset && rich) {
      if (auto result = ProgressMapper::fromRichPosition(epub, *rich, driverRenderer, pos.xpath == rich->xpath))
        p = *result;
    }
    return syncPosition(p);
  };
  const auto check = [&](const SavedProgressPosition& pos, const KOReaderRichPosition* rich = nullptr,
                         const SavedProgressPosition* alternate = nullptr) {
    Context c{};
    c.rows.book = sync;
    c.rows.local = syncPosition(CrossPointPosition{0, 2, 12});
    c.rows.primary.path = syncSpan(pos.xpath);
    c.rows.primary.percentage = pos.percentage;
    if (rich) {
      c.rows.primary.has_rich = 1;
      c.rows.primary.rich_path = syncSpan(rich->xpath);
      c.rows.primary.rich = {rich->pctQ,
                             rich->spineIndex,
                             rich->pageNumber,
                             rich->totalPages,
                             rich->paragraphIndex.value_or(0),
                             rich->paragraphIndex.has_value()};
    }
    puts("sync-reference");
    BookFault::step = 0;
    auto expected = map(pos, rich);
    float pct = pos.percentage;
    bool selected = false;
    if (alternate) {
      c.rows.alternate.path = syncSpan(alternate->xpath);
      c.rows.alternate.percentage = alternate->percentage;
      const auto other = map(*alternate, nullptr);
      if (xp_sync_compare(&expected, pct, &other, alternate->percentage) == 2) {
        selected = true;
        expected = other;
        pct = alternate->percentage;
      }
    }
    puts("sync-candidate");
    BookFault::step = 0;
    const auto comparison = xp_test_koreader_resolve(&progress, &c, .25f, alternate != nullptr, &runtime, &leaves);
    puts("sync-end");
    assert(!locked && c.selected == selected);
    assert(comparison == xp_sync_compare(&c.rows.local, .25f, &expected, pct));
    const auto& p = c.result;
    assert(p.spine == expected.spine && p.page == expected.page && p.pages == expected.pages &&
           p.offset == expected.offset && p.has_offset == expected.has_offset && p.resolved == expected.resolved &&
           p.mapped == expected.mapped && p.paragraph == expected.paragraph &&
           p.has_paragraph == expected.has_paragraph && p.li == expected.li && p.has_li == expected.has_li &&
           !memcmp(p.anchor, expected.anchor, sizeof(p.anchor)));
    return p;
  };
  const auto position = check(saved);
  const SavedProgressPosition start{"/body/DocFragment[1]/body", 0}, end{"", 1};
  check(start);
  check(end);
  check({"", .5f});
  check(start, nullptr, &saved);
  check(end, nullptr, &saved);
  check(saved, nullptr, &saved);
  KOReaderRichPosition rich{500000, 0, 4, 16, 2, saved.xpath};
  check({"", .5f}, &rich);
  rich.xpath.clear();
  check({"", .5f}, &rich);
  rich.paragraphIndex.reset();
  check({"", .5f}, &rich);
  rich.spineIndex = 1;
  check({"", .5f}, &rich);
  rich.spineIndex = 99;
  check({"", .5f}, &rich);

  // A missing or truncated section must not trigger indexing during mapping.
  const auto section = epub->getCachePath() + "/sections/0.bin";
  std::filesystem::rename(section, section + ".good");
  rich.spineIndex = 0;
  check(saved);
  check({"", .5f}, &rich);
  std::ofstream(section) << "bad";
  check(saved);
  check({"", .5f}, &rich);
  std::filesystem::rename(section + ".good", section);

  const auto path = epub->getCachePath() + "/progress.bin";
  const auto snapshot = [](const std::string& file) -> std::optional<std::string> {
    std::ifstream input(file, std::ios::binary);
    if (!input) return std::nullopt;
    return std::string(std::istreambuf_iterator<char>(input), {});
  };
  auto invalid = position;
  invalid.spine = -1;
  auto overflow = position;
  overflow.page = 65536;
  const auto withoutOffset = check(end);
  assert(position.has_offset && !withoutOffset.has_offset);
  for (const auto& p : {position, withoutOffset, invalid, overflow}) {
    const bool valid = p.spine >= 0 && p.page < 65536;
    for (int fault = 0; fault < (valid ? 4 : 1); ++fault) {
      auto reset = [&] {
        std::ofstream(path) << "old";
        std::filesystem::remove(path + ".tmp");
        BookFault::step = 0;
        BookFault::failAt = fault == 1 ? 1 : 0;
        HalFileTest::failNextWrite = fault == 2;
        HalFileTest::failRename = fault == 3;
      };
      puts("sync-reference");
      reset();
      uint8_t bytes[10];
      const auto length = xp_ui_reader_progress_encode(p.spine, p.page, 0, p.has_offset, p.offset, bytes);
      const bool ok = length && ProgressFile::writeAtomic(epub->getCachePath(), bytes, length);
      const auto final = snapshot(path), temporary = snapshot(path + ".tmp");
      assert(ok == (valid && fault == 0));
      puts("sync-candidate");
      reset();
      uint32_t action = 0;
      XpKoServices services{&action, [](void* ctx, uint32_t op, uint32_t a, uint32_t b) -> uint32_t {
                              if (op == XP_KO_PUBLISH) assert(a == XP_KO_FAILED && b == XP_KO_SAVE_FAILED);
                              if (op != XP_KO_REPAINT) *static_cast<uint32_t*>(ctx) = op + 1;
                              return 0;
                            }};
      xp_test_koreader_save(&services, syncSpan(epub->getCachePath()), &p, &leaves);
      puts("sync-end");
      assert(action == (ok ? XP_KO_RETURN_READER : XP_KO_PUBLISH) + 1);
      assert(final == snapshot(path) && temporary == snapshot(path + ".tmp"));
    }
  }
  HalFileTest::failRename = false;
}
