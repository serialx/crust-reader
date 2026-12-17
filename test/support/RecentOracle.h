#pragma once
#include <RecentBooksStore.h>

extern "C" bool xp_test_recent_read(const XpStoreJsonOps*);
extern "C" void xp_test_recent_emit(const XpStoreJsonOps*);
extern "C" void xp_test_recent_update(XpStoreBytes, XpStoreBytes, XpStoreBytes, XpStoreBytes);
extern "C" void xp_test_recent_move(XpStoreBytes, XpStoreBytes, XpStoreBytes, XpStoreBytes);

struct RecentOracle {
  static RecentOracle& getInstance() {
    static RecentOracle oracle;
    return oracle;
  }
  static const char* getFilePath() { return recent_books::PATH; }
  static bool loadFromFile() { return xp_recent_load(); }
  static bool saveToFile() { return xp_recent_save(); }
  static void toJson(const XpStoreJsonOps& ops) { xp_test_recent_emit(&ops); }
  static bool fromJson(const XpStoreJsonOps& ops) { return xp_test_recent_read(&ops); }
  static constexpr auto addBook = recent_books::addBook;
  static constexpr auto removeByPath = recent_books::removeByPath;
  static constexpr auto pruneMissing = xp_recent_prune;
  static void updateBook(std::string_view path, std::string_view title, std::string_view author,
                         std::string_view cover) {
    using recent_books::bytes;
    xp_test_recent_update(bytes(path), bytes(title), bytes(author), bytes(cover));
  }
  static void updatePath(std::string_view from, std::string_view to, std::string_view oldCache,
                         std::string_view newCache) {
    using recent_books::bytes;
    xp_test_recent_move(bytes(from), bytes(to), bytes(oldCache), bytes(newCache));
  }
};
