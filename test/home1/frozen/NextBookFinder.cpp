#include "NextBookFinder.h"

#include <FsHelpers.h>
#include <HalStorage.h>
#include <Logging.h>
#include <Memory.h>
#include <xp_epub_session.h>

#include <algorithm>
#include <string_view>

#include "CrossPointSettings.h"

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

int NextBookFinder::readNextLabels(const char* folder, const char* currentName, std::unique_ptr<char[]>* labels,
                                   size_t capacity) {
  auto dir = Storage.open(folder);
  if (!dir || !dir.isDirectory() || capacity == 0) return -1;
  auto name = makeUniqueNoThrow<char[]>(NAME_BUFFER_SIZE);
  if (!name) return -1;
  size_t count = 0;
  dir.rewindDirectory();
  for (auto file = dir.openNextFile(); file; file = dir.openNextFile()) {
    if (file.isDirectory()) continue;
    if (!file.getName(name.get(), NAME_BUFFER_SIZE)) return -1;
    if ((!SETTINGS.showHiddenFiles && name[0] == '.') || !isSupportedBookFile(name.get()) ||
        !FsHelpers::naturalLess(currentName, name.get()))
      continue;
    size_t at = 0;
    while (at < count && FsHelpers::naturalLess(labels[at].get(), name.get())) ++at;
    if (at == capacity) continue;
    const size_t bytes = strlen(name.get()) + 1;
    auto next = makeUniqueNoThrow<char[]>(bytes);
    if (!next) return -1;
    memcpy(next.get(), name.get(), bytes);
    count = std::min(count + 1, capacity);
    for (size_t i = count - 1; i > at; --i) labels[i] = std::move(labels[i - 1]);
    labels[at] = std::move(next);
  }
  for (size_t i = 0; i < count; ++i)
    if (char* dot = strrchr(labels[i].get(), '.')) *dot = 0;
  return static_cast<int>(count);
}

int32_t xp_native_next_labels(const char* folder, const char* current, char* labels[3]) {
  std::unique_ptr<char[]> found[3];
  const int count = NextBookFinder::readNextLabels(folder, current, found, std::size(found));
  for (int i = 0; i < count; ++i) labels[i] = found[i].release();
  return count;
}
void xp_native_next_label_free(char* label) { delete[] label; }
