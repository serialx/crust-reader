#include <gtest/gtest.h>
#include <xp_library_list.h>
#include <xp_recent_store.h>

#include "LibraryBuilder.h"
#include "LibraryMetadata.h"
#include "physical_defaults.h"

namespace {
std::vector<std::string> effects;
std::string recentJson;
const char* path(XpAppText text) { return reinterpret_cast<const char*>(text.data); }
XpStoreBytes span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), strlen(s)}; }

class LibraryListData : public testing::Test {
 public:
  static void SetUpTestSuite() {
    static auto legacy = appTestLegacy();
    static auto runtime = appTestRuntime();
    static auto resources = appTestResources();
    static auto epub = unexpectedEpubLeaves();
    static const XpClippingPhysical clips{
        .open = &AppFixtureUnexpected<decltype(XpClippingPhysical::open), 0>::call,
        .seek_relative = &AppFixtureUnexpected<decltype(XpClippingPhysical::seek_relative), 1>::call,
        .available = &AppFixtureUnexpected<decltype(XpClippingPhysical::available), 2>::call,
        .truncate = &AppFixtureUnexpected<decltype(XpClippingPhysical::truncate), 3>::call,
        .is_directory = &AppFixtureUnexpected<decltype(XpClippingPhysical::is_directory), 4>::call,
        .next = &AppFixtureUnexpected<decltype(XpClippingPhysical::next), 5>::call,
        .name = &AppFixtureUnexpected<decltype(XpClippingPhysical::name), 6>::call,
        .epoch_seconds = &AppFixtureUnexpected<decltype(XpClippingPhysical::epoch_seconds), 7>::call,
        .random = &AppFixtureUnexpected<decltype(XpClippingPhysical::random), 8>::call,
        .identity = &AppFixtureUnexpected<decltype(XpClippingPhysical::identity), 9>::call,
    };
    epub.clipping_physical = &clips;
    epub.native_path_hash = [](XpAppText) -> uint64_t { return 71; };
    epub.path_remove = [](XpAppText p) -> uint8_t {
      effects.emplace_back(path(p));
      return Storage.remove(path(p));
    };
    epub.path_remove_tree = epub.path_remove;
    resources.path_exists = [](XpAppText p) -> uint8_t { return Storage.exists(path(p)); };
    resources.library_count = [](void* raw, uint8_t* header) -> uint64_t {
      auto& file = *static_cast<HalFile*>(raw);
      return file.read(header, 64) == 64 ? file.fileSize64() : 0;
    };
    resources.library_row = [](void* raw, uint32_t at, uint8_t* out, size_t n) -> uint8_t {
      auto& file = *static_cast<HalFile*>(raw);
      return file.seekSet(at) && file.read(out, n) == static_cast<int>(n);
    };
    resources.library_rebuild = library::homeRebuildServices;
    XpAppCompatibility compatibility{};
    const XpAppPlatform platform{&legacy, &resources, &runtime, &epub};
    ASSERT_EQ(xp_app_init(&platform, &compatibility), XP_APP_OK);
  }
};
}  // namespace

const XpLibraryStorage XP_LIBRARY_STORAGE{
    [](void* f) { return Storage.openFileForRead("LIBIDX", library::libraryIndexPath(), *static_cast<HalFile*>(f)); },
    [](const uint8_t*) -> uint32_t { return 0; },
    [](void* s, size_t n) {
      auto& out = *static_cast<std::string*>(s);
      out.resize(n);
      return reinterpret_cast<uint8_t*>(out.data());
    },
    [](const char*) { effects.emplace_back("sleep"); },
    [](const uint8_t*) { effects.emplace_back("cache error"); },
    [](void* cache, const uint8_t* failed) {
      std::string().swap(*static_cast<std::string*>(cache));
      effects.emplace_back(failed ? "failure" : "success");
    },
    [] { ADD_FAILURE() << "unexpected lookup OOM"; }};

const XpRecentStorage XP_RECENT_STORAGE{
    .lock = [](bool) {},
    .exists = [](const uint8_t* p) { return Storage.exists(reinterpret_cast<const char*>(p)); },
    .read = [](void*) { return XpStoreBytes{}; },
    .init = [](void*) { recentJson.clear(); },
    .destroy = [](void*) {},
    .append =
        [](void*, const uint8_t* bytes, size_t n) {
          recentJson.append(reinterpret_cast<const char*>(bytes), n);
          return true;
        },
    .mkdir = []() {},
    .write =
        [](void*) {
          effects.emplace_back("recent.json");
          return true;
        },
    .log = [](uint32_t, size_t, XpStoreBytes) {}};

TEST_F(LibraryListData, MetadataDirtyAndReopen) {
  for (bool metadata : {false, true}) {
    fake::reset();
    fake::add("/Shelf/A.epub");
    bookMetadata["/Shelf/A.epub"] = {"First", "One", true};
    XpLibraryList index{};
    HalFile file;
    uint8_t rejection = 0;
    ASSERT_FALSE(xp_library_list_open(&index, &file, true, metadata, &rejection));
    XpLibraryStats stats{};
    ASSERT_TRUE(xp_library_rebuild(&stats, metadata));
    ASSERT_EQ(fake::parses, metadata ? 1u : 0u);
    auto expected = fake::files[library::libraryIndexPath()]->bytes;
    ASSERT_TRUE(xp_library_list_open(&index, &file, true, metadata, &rejection));
    std::string title, author, name, book;
    ASSERT_TRUE(xp_library_list_row(&index, 2, 0, XP_LIST_DISPLAY, &title, &author, &name));
    EXPECT_EQ(title, metadata ? "First" : "A.epub");
    EXPECT_EQ(author, metadata ? "One" : "");
    EXPECT_EQ(name, "A.epub");
    ASSERT_TRUE(xp_library_list_row(&index, 1, 0, XP_LIST_PATH, &book, nullptr, nullptr));
    EXPECT_EQ(book, "/Shelf/A.epub");
    uint8_t query[] = "ONE";
    uint16_t rows[10]{};
    EXPECT_EQ(xp_library_list_filter(&index, 2, query, 3, rows, &author, false), metadata ? 1 : 0);
    char t[256]{}, a[256]{}, f[256]{};
    ASSERT_TRUE(xp_library_list_row(&index, 2, 0, XP_LIST_REPLAY, t, a, f));
    EXPECT_EQ(title, *t ? t : f);
    EXPECT_STREQ(a, metadata ? "One" : "");
    EXPECT_EQ(name, f);
    xp_recent_add(span(book.c_str()), span("Book"), span("Author"), span(""));
    uint8_t count = 0;
    ASSERT_TRUE(xp_library_list_pins(&index, rows, &count));
    EXPECT_EQ(count, 1);
    EXPECT_EQ(rows[0], 0);
    ASSERT_TRUE(xp_library_list_remove(span(book.c_str()), nullptr, {}));
    EXPECT_TRUE(Storage.exists(book.c_str()));
    file.close();
    EXPECT_FALSE(xp_library_list_open(&index, &file, true, !metadata, &rejection));
    file.close();
    ASSERT_TRUE(library::markLibraryIndexDirty());
    EXPECT_FALSE(xp_library_list_open(&index, &file, true, metadata, &rejection));
    EXPECT_FALSE(file.isOpen());
    ASSERT_TRUE(xp_library_list_open(&index, &file, false, !metadata, &rejection));
    file.close();
    ASSERT_TRUE(xp_library_rebuild(&stats, metadata));
    EXPECT_EQ(fake::files[library::libraryIndexPath()]->bytes, expected);
    EXPECT_FALSE(library::isLibraryIndexDirty());
  }
}

TEST_F(LibraryListData, ConfirmedDeleteOrdersCacheClippingsAndRecentEvenWhenRemovalFails) {
  const auto book = span("/Book.epub");
  const std::string clip = "/.crosspoint/clippings/epub_71.bin";
  for (bool fail : {false, true}) {
    fake::reset();
    fake::add("/Book.epub");
    fake::add("/.crosspoint/cache");
    fake::add(clip);
    fake::add(clip + ".deleted");
    xp_recent_add(book, span("Book"), span("Author"), span(""));
    effects.clear();
    if (fail) fake::failRemove = 0;
    std::string cache = "/.crosspoint/cache";
    EXPECT_EQ(xp_library_list_remove(book, &cache, span(cache.c_str())), !fail);
    EXPECT_TRUE(cache.empty());
    std::vector<std::string> expected{"/Book.epub"};
    if (!fail) expected.insert(expected.end(), {"sleep", "/.crosspoint/cache", clip, clip + ".deleted"});
    expected.emplace_back(fail ? "failure" : "success");
    expected.emplace_back("recent.json");
    EXPECT_EQ(effects, expected);
    EXPECT_EQ(recentJson, R"({"books":[]})");
    EXPECT_EQ(xp_recent_at(0, nullptr), 0u);
    EXPECT_EQ(Storage.exists("/Book.epub"), fail);
  }
}
