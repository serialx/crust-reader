#include <FsHelpers.h>
#include <HalStorage.h>
#include <Logging.h>

#include <cstring>

#include "BookCacheUtils.h"
#include "CrossPointSettings.h"
#include "NextBookFinder.h"

// Book adapter
bool isBookCacheDirectoryName(const char* name) {
  if (!name) {
    return false;
  }

  constexpr char EPUB_PREFIX[] = "epub_";
  constexpr char TXT_PREFIX[] = "txt_";
  constexpr char XTC_PREFIX[] = "xtc_";

  return strncmp(name, EPUB_PREFIX, std::size(EPUB_PREFIX) - 1) == 0 ||
         strncmp(name, TXT_PREFIX, std::size(TXT_PREFIX) - 1) == 0 ||
         strncmp(name, XTC_PREFIX, std::size(XTC_PREFIX) - 1) == 0;
}

extern "C" {
bool xp_book_show_hidden() { return SETTINGS.showHiddenFiles; }
bool xp_book_less(const char* a, const char* b) { return FsHelpers::naturalLess(a, b); }
bool xp_book_remove_dir(const char* path) { return Storage.removeDir(path); }
void xp_book_cache_failure(const char* prefix, const char* path) { LOG_ERR("BookCache", "%s%s", prefix, path); }
void xp_book_cache_checked(const char* path) { LOG_DBG("BookCache", "Done checking metadata cache for: %s", path); }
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
