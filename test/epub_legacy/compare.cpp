#include <Epub.h>
#include <xp_book.h>

#include <array>
#include <cassert>
#include <cstdarg>
#include <cstddef>
#include <cstdio>
#include <cstring>
#include <limits>
#include <memory>
#include <string>
#include <string_view>
#include <variant>

#include "OwnerAllocations.h"

// Keep event recording out of the allocator trace.
struct Trace {
  std::array<std::array<char, 512>, 16> rows{};
  size_t count{};
  bool operator==(const Trace&) const = default;
};
static Trace trace;
static int flags;
static uint64_t size;
static uint32_t stamp;

static void record(const char* format, ...) {
  assert(trace.count < trace.rows.size());
  auto& buf = trace.rows[trace.count++];
  va_list args;
  va_start(args, format);
  vsnprintf(buf.data(), buf.size(), format, args);
  va_end(args);
}

#define LOG_ERR(tag, ...) record(tag __VA_ARGS__)
#define LOG_INF(tag, ...) record(tag __VA_ARGS__)
struct RecordingSource {
  explicit operator bool() const { return flags & 1; }
  uint64_t fileSize64() const {
    record("size");
    return size;
  }
  uint32_t modificationTime() const {
    record("stamp");
    return stamp;
  }
  ~RecordingSource() { record("close"); }
};
struct StorageFake {
  RecordingSource open(const char* path) {
    record("open %s", path);
    return {};
  }
  bool exists(const char* path) {
    record("exists %s", path);
    const std::string_view name(path);
    if (name.ends_with("/sections")) return flags & 8;
    return flags & (name.find('_', name.find("epub_") + 5) != std::string_view::npos ? 2 : 4);
  }
  bool removeDir(const char* path) {
    record("remove %s", path);
    return flags & 16;
  }
  bool rename(const char* from, const char* to) {
    record("rename %s %s", from, to);
    return flags & 32;
  }
} recordingCard;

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
// legacy

struct ProbeText {
  const uint8_t* data;
  size_t len;
};
static const char* cstr(ProbeText name) {
  assert(!name.data[name.len]);
  return reinterpret_cast<const char*>(name.data);
}
static std::string owned(ProbeText name) { return {cstr(name), name.len}; }
// accessors
using BookReader = std::variant<Epub>;
namespace sourcecover {
Epub& book(void* raw) { return std::get<Epub>(*static_cast<BookReader*>(raw)); }
}  // namespace sourcecover

extern "C" uint8_t exists(ProbeText name) { return recordingCard.exists(cstr(name)); }
extern "C" uint8_t remove_tree(ProbeText name) { return recordingCard.removeDir(cstr(name)); }
extern "C" uint8_t rename_cache(ProbeText from, ProbeText to) { return recordingCard.rename(cstr(from), cstr(to)); }
extern "C" void log_line(uint8_t level, ProbeText tag, ProbeText line) {
  std::string_view message(reinterpret_cast<const char*>(line.data), line.len);
  assert(level == (message.starts_with("Moved") ? 2 : 1));
  record("%.*s%.*s", int(tag.len), tag.data, int(line.len), line.data);
}
extern "C" BookReader* open_book(const char*);
#define makeUniqueNoThrow reserveOwner
// current

extern "C" int compare(const char* path) {
  refuse = true;
  const auto baseline = live;
  if (open_book(path) || trace.count || requests != 1) return 1;
  if (live != baseline || allocations > 1) return 1;
  refuse = false;
  for (flags = 0; flags < 64; ++flags) {
    for (auto bytes : {uint64_t{0}, uint64_t{12345}, uint64_t{0x100000002}, UINT64_MAX}) {
      size = bytes;
      stamp = static_cast<uint32_t>(bytes);
      bool identified = false;
      trace = {};
      auto a = legacy::Epub::findCachePath(path, "/.crosspoint", &identified);
      auto expected = trace;
      trace = {};
      requests = 0;
      auto before = live;
      peak = before;
      largest = 0;
      allocations = 0;
      std::unique_ptr<BookReader> book(open_book(path));
      if (!book || requests != 1 || a != std::get<Epub>(*book).getCachePath() || trace != expected) return 1;
      // One owner plus at most one allocation each for its path and selected
      // directory. No temporary directory, section path or second owner.
      if (allocations > 3 || peak != live || largest > std::max({sizeof(BookReader), strlen(path) + 32, a.size() + 32}))
        return 1;
      book.reset();
      if (live != before) return 1;
    }
  }
  return 0;
}
