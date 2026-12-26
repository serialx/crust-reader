#include <xp_book.h>

#include <cstdarg>
#include <cstdio>
#include <limits>
#include <string>
#include <vector>

static std::vector<std::string> trace;
static int flags;
static uint64_t size;
static uint32_t stamp;

static void record(const char* format, ...) {
  char buf[512];
  va_list args;
  va_start(args, format);
  vsnprintf(buf, sizeof(buf), format, args);
  va_end(args);
  trace.emplace_back(buf);
}

#define LOG_ERR(tag, ...) record(tag __VA_ARGS__)
#define LOG_INF(tag, ...) record(tag __VA_ARGS__)
struct HalFile {
  explicit operator bool() const { return flags & 1; }
  uint64_t fileSize64() const {
    record("size");
    return size;
  }
  uint32_t modificationTime() const {
    record("stamp");
    return stamp;
  }
  ~HalFile() { record("close"); }
};
struct StorageFake {
  HalFile open(const char* path) {
    record("open %s", path);
    return {};
  }
  bool exists(const char* path) {
    record("exists %s", path);
    const std::string name(path);
    if (name.ends_with("/sections")) return flags & 8;
    return flags & (name.find('_', name.find("epub_") + 5) != std::string::npos ? 2 : 4);
  }
  bool removeDir(const char* path) {
    record("remove %s", path);
    return flags & 16;
  }
  bool rename(const char* from, const char* to) {
    record("rename %s %s", from, to);
    return flags & 32;
  }
} Storage;

static size_t xp_book_epub_key(uint64_t hash, uint8_t* out) {
  auto key = "/epub_" + std::to_string(hash);
  std::copy(key.begin(), key.end(), out);
  return key.size();
}

namespace legacy {
struct Epub {
  static std::string makeCachePath(const std::string&, const std::string&, const std::string&, bool*);
  static std::string findCachePath(const std::string&, const std::string&, bool*);
};
}  // namespace legacy
namespace current {
struct Epub {
  static std::string makeCachePath(const std::string&, const std::string&, const std::string&, bool*);
  static std::string findCachePath(const std::string&, const std::string&, bool*);
};
}  // namespace current
// legacy
// current

extern "C" int compare(const char* path) {
  for (flags = 0; flags < 64; ++flags) {
    for (auto bytes : {uint64_t{0}, uint64_t{12345}, uint64_t{0x100000002}, UINT64_MAX}) {
      size = bytes;
      stamp = static_cast<uint32_t>(bytes);
      bool before = false, after = true;
      trace.clear();
      auto a = legacy::Epub::findCachePath(path, "/.crosspoint", &before);
      auto expected = trace;
      trace.clear();
      auto b = current::Epub::findCachePath(path, "/.crosspoint", &after);
      if (a != b || before != after || trace != expected) return 1;
    }
  }
  return 0;
}
