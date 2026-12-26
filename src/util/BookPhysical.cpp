#include <FsHelpers.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <strings.h>

#include <algorithm>
#include <cstring>
#include <string_view>

#include "BookCacheUtils.h"
#include "CrossPointSettings.h"
#include "NextBookFinder.h"

// Book adapter
namespace {
constexpr size_t NAME_BUFFER_SIZE = 500;

bool isSupportedBookFile(const std::string_view name) {
  // Formats ReaderActivity can open (bmp is a viewer, not a book, so it is excluded)
  return FsHelpers::hasReflowableBookExtension(name) || FsHelpers::hasXtcExtension(name);
}
}  // namespace

std::vector<std::string> NextBookFinder::findNextBooks(const std::string& currentBookPath, const size_t maxCount) {
  std::vector<std::string> result;
  if (maxCount == 0 || currentBookPath.empty()) {
    return result;
  }

  const std::string folder = FsHelpers::extractFolderPath(currentBookPath);
  const auto lastSlash = currentBookPath.find_last_of('/');
  const std::string currentName =
      lastSlash == std::string::npos ? currentBookPath : currentBookPath.substr(lastSlash + 1);

  auto dir = Storage.open(folder.c_str());
  if (!dir || !dir.isDirectory()) {
    LOG_ERR("NBF", "Cannot open folder: %s", folder.c_str());
    return result;
  }
  dir.rewindDirectory();

  const auto nameBuffer = makeUniqueNoThrow<char[]>(NAME_BUFFER_SIZE);
  if (!nameBuffer) {
    LOG_ERR("NBF", "OOM: %d bytes", static_cast<int>(NAME_BUFFER_SIZE));
    dir.close();
    return result;
  }

  // Heap use is bounded: at most maxCount+1 short filename strings live at once (the
  // file browser holds a whole folder in the same std::string form). A failed
  // allocation here would abort like any STL growth in this codebase; the reserve
  // below makes vector growth a single up-front allocation.
  result.reserve(maxCount + 1);
  const auto less = [](const std::string& a, const std::string& b) { return FsHelpers::naturalLess(a, b); };

  for (auto file = dir.openNextFile(); file; file = dir.openNextFile()) {
    if (file.isDirectory()) {
      continue;
    }
    file.getName(nameBuffer.get(), NAME_BUFFER_SIZE);
    if (!SETTINGS.showHiddenFiles && nameBuffer[0] == '.') {
      continue;
    }
    if (!isSupportedBookFile(nameBuffer.get())) {
      continue;
    }
    std::string name{nameBuffer.get()};
    // Keep only files ordering strictly after the current one; equal names (the book
    // itself, or a case-variant of it) compare "not less" both ways and drop out here.
    if (!FsHelpers::naturalLess(currentName, name)) {
      continue;
    }
    // Bounded insertion sort: keep the maxCount lowest-ordering candidates
    if (result.size() >= maxCount && !less(name, result.back())) {
      continue;
    }
    const auto pos = std::lower_bound(result.begin(), result.end(), name, less);
    result.insert(pos, std::move(name));
    if (result.size() > maxCount) {
      result.pop_back();
    }
  }
  dir.close();

  return result;
}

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

// Rust passes a counted path. The native outbox supplies its terminated destination.
extern "C" void xp_book_sleep_changed(const uint8_t* bytes, size_t size) {
  auto path = std::string_view(reinterpret_cast<const char*>(bytes), size);
  path = path.substr(0, path.find('\0'));
  while (path.starts_with("//")) path.remove_prefix(1);
  if (!(path.size() == 10 && strncasecmp(path.data(), "/sleep.bmp", 10) == 0) &&
      !(path.size() >= 7 && strncasecmp(path.data(), "/sleep/", 7) == 0) &&
      !(path.size() >= 8 && strncasecmp(path.data(), "/.sleep/", 8) == 0)) {
    return;
  }
  auto dir = Storage.open("/.crosspoint");
  if (!dir || !dir.isDirectory()) return;
  char cachePath[64] = "/.crosspoint/";
  constexpr size_t DIR_LEN = 13;
  char* const name = cachePath + DIR_LEN;
  for (auto entry = dir.openNextFile(); entry; entry = dir.openNextFile()) {
    name[0] = '\0';
    entry.getName(name, sizeof(cachePath) - DIR_LEN);
    entry.close();
    // Only sleep_<key>.bmp: sleep_frame.bin must stay.
    const size_t len = strlen(name);
    if (len > 4 && strncmp(name, "sleep_", 6) == 0 && strcmp(name + len - 4, ".bmp") == 0) Storage.remove(cachePath);
  }
}

void sleepImageChanged(const char* path) {
  xp_book_sleep_changed(reinterpret_cast<const uint8_t*>(path), strlen(path));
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
