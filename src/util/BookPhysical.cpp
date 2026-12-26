#include <FsHelpers.h>
#include <HalStorage.h>
#include <Logging.h>

#include "BookCacheUtils.h"
#include "CrossPointSettings.h"
#include "NextBookFinder.h"

// Book adapter
using BookNames = std::vector<std::string>;
extern "C" {
bool xp_book_show_hidden() { return SETTINGS.showHiddenFiles; }
bool xp_book_less(const char* a, const char* b) { return FsHelpers::naturalLess(a, b); }
void xp_book_folder_error(const char* path) { LOG_ERR("NBF", "Cannot open folder: %s", path); }
void xp_book_name_oom(int n) { LOG_ERR("NBF", "OOM: %d bytes", n); }
void xp_book_names_reserve(BookNames* names, size_t count) { names->reserve(count); }
const char* xp_book_name_at(const BookNames* names, size_t i) { return (*names)[i].c_str(); }
void xp_book_name_insert(BookNames* names, size_t at, const char* name) { names->emplace(names->begin() + at, name); }
void xp_book_name_pop(BookNames* names) { names->pop_back(); }
void xp_book_find(const char* folder, const char* current, size_t limit, BookNames* names);

bool xp_book_remove_dir(const char* path) { return Storage.removeDir(path); }
void xp_book_cache_failure(const char* prefix, const char* path) { LOG_ERR("BookCache", "%s%s", prefix, path); }
void xp_book_cache_checked(const char* path) { LOG_DBG("BookCache", "Done checking metadata cache for: %s", path); }
}

BookNames NextBookFinder::findNextBooks(const std::string& path, size_t limit) {
  BookNames names;
  if (limit && !path.empty()) {
    const auto folder = FsHelpers::extractFolderPath(path);
    xp_book_find(folder.c_str(), path.c_str() + (path.rfind('/') + 1), limit, &names);
  }
  return names;
}

#ifdef XP_APP_TEST
extern "C" int xp_test_book_labels(const char*, const char*, char**);
int NextBookFinder::readNextLabels(const char* folder, const char* current, std::unique_ptr<char[]>* out, size_t n) {
  if (n != 3) return -1;
  char* names[3]{};
  int count = xp_test_book_labels(folder, current, names);
  for (int i = 0; i < count; ++i) out[i].reset(names[i]);
  return count;
}
#endif
