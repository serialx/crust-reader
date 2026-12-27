#include <cassert>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <memory>
#include <string>
#include <variant>
namespace library {
struct ClixHeader {
  uint8_t bytes[64];
};
}  // namespace library

struct HalFile;
extern HalFile current;
struct HalFile {
  ~HalFile();
  explicit operator bool() const { return true; }
  uint32_t modificationTime() const { return 0; }
  int fault;
  std::string trace;
  bool isOpen() {
    trace += "o";
    return fault != 1;
  }
  bool seekSet(uint32_t at) {
    trace += "s" + std::to_string(at);
    return fault != 2;
  }
  int read(uint8_t* data, size_t n) {
    trace += "r" + std::to_string(n);
    return fault == 3 ? -1 : static_cast<int>(n) - (fault == 4);
  }
  uint64_t fileSize64() {
    trace += "z";
    return 12345678901ULL;
  }
};
struct XpAppPoint {
  int x, y;
};
struct XpUiRect {
  int16_t x, y, w, h;
};
enum Color : uint8_t { Clear = 0, DarkGray = 3, White = 1, LightGray = 5, Black = 16 };
struct Output {
  void drawPixel(int x, int y, bool ink) const { printf("%d %d %d ", x, y, ink); }
  template <Color color>
  void drawPixelDither(int x, int y) const {
    assert(color == Color::LightGray);
    drawPixel(x, y, ((x | y) & 1) == 0);
  }
  // MASK
  void fillPolygon(const int* xs, const int* ys, int n, bool ink) {
    for (int i = 0; i < n; ++i) printf("%d %d ", xs[i], ys[i]);
    printf("%d\n", ink);
  }
};
static Output output;
static Output* target = &output;
extern "C" void pixel(int x, int y, bool ink) { output.drawPixel(x, y, ink); }
extern "C" void polygon(const int* xs, const int* ys, bool ink) { output.fillPolygon(xs, ys, 5, ink); }

static Output& renderer = output;
HalFile current;
HalFile::~HalFile() {
  if (this != &current) current.trace = trace;
}
using XpAppBookKind = uint8_t;
enum { XP_APP_BOOK_REFLOWABLE, XP_APP_BOOK_XTC };
struct XpAppText {
  const uint8_t* data;
  size_t len;
};
static std::string owned(XpAppText t) { return {reinterpret_cast<const char*>(t.data), t.len}; }
struct Epub {
  std::string path;
  explicit Epub(std::string name, const char* cache = "/.crosspoint") : path(std::move(name)) {
    printf("epub %s %s ", path.c_str(), cache);
  }
  const std::string& getPath() const { return path; }
  void setCachePath(const char* name) { assert(std::string(name).starts_with("/.crosspoint/epub_")); }
};
struct Xtc {
  Xtc(std::string path, const char* cache) { printf("xtc %s %s ", path.c_str(), cache); }
};
using BookReader = std::variant<Epub, Xtc>;
namespace sourcecover {
Epub& book(void* raw) { return std::get<Epub>(*static_cast<BookReader*>(raw)); }
}  // namespace sourcecover
struct StorageFake {
  HalFile open(const char*) { return {}; }
} Storage;
#define LOG_ERR(...) std::abort()
extern "C" uint8_t exists(XpAppText) { return 1; }
extern "C" uint8_t remove_tree(XpAppText) { std::abort(); }
extern "C" uint8_t rename_cache(XpAppText, XpAppText) { std::abort(); }
extern "C" void log_line(uint8_t, XpAppText, XpAppText) { std::abort(); }
template <typename T, typename... Args>
auto makeUniqueNoThrow(Args&&... args) {
  if (current.fault == 5) return std::unique_ptr<T>();
  return std::make_unique<T>(std::forward<Args>(args)...);
}
namespace library {
enum class ClixValidity : uint8_t {};
int clixValidityName(ClixValidity value) { return static_cast<int>(value); }
}  // namespace library
#define LOG_INF(tag, msg, code) printf("reject %d ", code)
extern "C" void rejected(uint8_t code) { LOG_INF("LIBIDX", "index rejected: %s", code); }
extern "C" void* xp_home_index() { return new HalFile(current); }
extern "C" void report(uint64_t size, bool ok) {
  printf("%llu %d %s ", static_cast<unsigned long long>(size), ok, current.trace.c_str());
}
extern "C" void release_book(void* book) { delete static_cast<BookReader*>(book); }

// ORIGINALS

extern "C" bool next(XpUiRect* rect, uint8_t* code) {
  int x, y, w, h, paint, fault;
  if (scanf("%d%d%d%d%d%d", &x, &y, &w, &h, &paint, &fault) != 6) return false;
  current.fault = fault;
  current.trace.clear();
  *rect = {int16_t(x), int16_t(y), int16_t(w), int16_t(h)};
  *code = paint;
  return true;
}

#ifndef RUST_PROBE
int main() {
  XpUiRect rect;
  uint8_t paint;
  while (next(&rect, &paint)) {
    const auto [x, y, w, h] = rect;
    auto file = new HalFile(current);
    uint8_t bytes[64]{};
    const auto size = library_count(file, bytes);
    const auto ok = library_row(file, w, bytes, paint % 65);
    library_close(file, paint);
    report(size, ok);
    delete static_cast<BookReader*>(book_open(paint, {reinterpret_cast<const uint8_t*>("/book"), 5}));
    rounded_mask(rect, 18, 2);
    XpAppPoint points[] = {{x, y}, {x + w, y}, {x + w, y + h}, {x + w / 2, y + h - h / 3}, {x, y + h}};
    polygon_draw(points, 5, paint == 1);
  }
}
#endif
