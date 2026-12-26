// Deliberately allocation-free HAL. Observe only allocations made by the widget.
#include <xp_epub_session.h>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <new>
#include <string_view>

#include "NextBookFinder.h"

static bool locked, removed, watching, noFolder;
static int fail, attempts, badName, stop;
static const char* const* files;
static void trace(const char* fmt, ...) {
  assert(!locked);
  va_list args;
  va_start(args, fmt);
  std::vprintf(fmt, args);
  va_end(args);
  std::puts("");
}

static bool deny(size_t size, bool checked) {
  if (!watching) return false;
  const bool reject = ++attempts == fail;
  if (checked && size != 500)
    trace("owner %s", reject ? "refused" : "accepted");
  else
    trace("%s %zu", reject ? "refused" : "request", size);
  return reject;
}
void* operator new(size_t n) {
  if (deny(n, false)) throw std::bad_alloc();
  return std::malloc(n);
}
void operator delete(void* p) noexcept { std::free(p); }
void operator delete(void* p, size_t) noexcept { std::free(p); }

template <typename T, typename... Args>
  requires(!std::is_array_v<T>)
std::unique_ptr<T> makeUniqueNoThrow(Args&&... args) {
  if (deny(sizeof(T), true)) return {};
  void* block = std::malloc(sizeof(T));
  return std::unique_ptr<T>(new (block) T(std::forward<Args>(args)...));
}
template <typename T>
  requires std::is_unbounded_array_v<T>
std::unique_ptr<T> makeUniqueNoThrow(size_t n) {
  if (deny(n, true)) return {};
  watching = false;
  auto p = std::make_unique<T>(n);
  watching = true;
  return p;
}

struct HalFile {
  int pos = 0;
  const char* name = nullptr;
  explicit operator bool() const { return name; }
  bool isDirectory() const { return name && (*name == '/' || *name == '@'); }
  void rewindDirectory() { trace("rewind"); }
  bool close() {
    trace("close");
    return true;
  }
  HalFile openNextFile() {
    trace("next %d", pos);
    if (pos == stop || !files[pos]) return {};
    return {pos, files[pos++]};
  }
  size_t getName(char* dst, size_t n) {
    trace("name %d %zu", pos, n);
    if (pos == badName) return 0;  // The HAL left the previous bytes in place.
    std::snprintf(dst, n, "%s", name);
    return std::strlen(dst);
  }
};
static struct {
  HalFile open(const char* path) {
    trace("open %s %s", path, removed || noFolder ? "missing" : "ok");
    return {0, removed || noFolder ? nullptr : "/"};
  }
} Storage;
#define LOG_ERR(tag, ...) trace(__VA_ARGS__)
#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define FREEINK_UC8253_RESIDENT_ONLY 1
using portMUX_TYPE = int;
#define portMUX_INITIALIZER_UNLOCKED 0
#define taskENTER_CRITICAL(x) \
  do {                        \
    assert(!locked);          \
    locked = true;            \
  } while (0)
#define taskEXIT_CRITICAL(x) \
  do {                       \
    assert(locked);          \
    locked = false;          \
  } while (0)
struct PresentationSource {};
struct GfxRenderer {
  void forgetPresentation(const PresentationSource*) { trace("forget"); }
};
static struct {
  bool band = true;
  bool usesBandPath() { return band; }
} display;
struct CrossPointSettings {
  enum { OFF = 0 };
  bool showHiddenFiles = false;
  int longPressButtonBehavior = 0;
} SETTINGS;
namespace haptic_feedback {
void touchAction(bool) { trace("touch"); }
}  // namespace haptic_feedback

static void drive(auto key, auto commit, auto reject, int rows) {
  auto button = [&](uint32_t bit) {
    XpUiInput input{};
    if (bit == XP_UI_CONFIRM || bit == XP_UI_BACK || SETTINGS.longPressButtonBehavior)
      input.released = bit;
    else
      input.pressed = bit;
    key(input);
  };
  button(XP_UI_NAV_PREVIOUS);
  button(XP_UI_CONFIRM);  // Home
  button(XP_UI_NAV_NEXT);
  for (int i = 0; i < rows - 1; ++i) {
    button(XP_UI_CONFIRM);
    button(XP_UI_NAV_NEXT);
  }
  commit();
  XpUiInput held{};
  held.held = XP_UI_CONFIRM;
  held.touch_flags = XP_UI_TOUCH_HELD;
  key(held);
  reject();
  button(XP_UI_BACK);
  key(held);
  commit();
  button(XP_UI_CONFIRM);
  button(XP_UI_BACK);
}
#include "menu.inc"

static void run(const char* path, const char* const* entries, int name = -1, int last = -1) {
  files = entries;
  badName = name;
  stop = last;
  int total = 0;
  for (fail = 0; fail <= total; ++fail) {
    removed = false;
    attempts = 0;
    trace("case %s %d %d %d", path, name, last, fail);
    watching = true;
    try {
      exercise(path);
    } catch (const std::bad_alloc&) {
      trace("fatal.new");
    }
    watching = false;
    assert(!locked);
    if (!fail)
      total = attempts;
    else
      assert(attempts >= fail);
  }
}
int main() {
  for (int code = 0; code < 256; ++code) reason(code);
  const char* empty[] = {nullptr};
  const char* one[] = {"B2.md", nullptr};
  const char* tied[] = {"B2.md", "b003.txt", "b4.xtch", "B004.XTCH", "b01.EPUB", "B10.epub", nullptr};
  const char* mixed[] = {"@directory.epub", "B0.md",  ".hidden.txt", ".xtc",    "b.bmp", "b5.XTc",
                         "b003.txt",        "B3.TXT", "B1.epub",     "b1.EPUB", "B2.md", "B20.epub",
                         "b1.1.epub",       "A.txt",  "\xff.txt",    nullptr};
  std::string longName(494, 'w');
  longName += ".epub";
  // A name that just fits followed by one whose extension is cut off.
  const std::string utf8 = "tome-été-numéro-十二.md";
  std::string clipped(495, 'u');
  clipped += ".epub";
  const char* boundary[] = {utf8.c_str(), longName.c_str(), clipped.c_str(), nullptr};
  const char* large[] = {longName.c_str(),
                         "x.volume.with.dots.and.spaces.txt",
                         "z.long.book.title.excluded.md",
                         "y.long.book.title.excluded.xtc",
                         "v.long.book.title.inserted.epub",
                         nullptr};
  for (bool band : {true, false}) {
    display.band = band;
    SETTINGS.longPressButtonBehavior = !band;
    run("", empty);
    run("/a.epub", empty);
    run("a.xtch", one);
    run("/b1.epub", tied);
    run("/b99.xtc", tied);
    run("/series/A.epub", mixed, 6);
    run("/series/B.xtc", mixed, -1, 8);
    run("/first.epub", boundary);
    run("/a very long folder with spaces/first lengthy volume number 1.epub", large);
    noFolder = true;
    run("/absent/title.xtc", mixed);
    noFolder = false;
    for (bool hidden : {false, true}) {
      SETTINGS.showHiddenFiles = hidden;
      // The former home1/Books.cpp initial finder matrix, in fake card order.
      const char* home[] = {".hidden.txt", "B1.TXT",  "@folder", "b0.bmp", "b002.md",  "b1.txt", "b11.xtch",
                            "b2.MD",       "b2.epub", "b3.xtc",  "z.png",  "\xff.txt", nullptr};
      for (auto path : {"!", "b1.txt", "b2.md", "z.png"}) run(path, home);
      run("/!", mixed);
      run("/books/b1.epub", mixed);
    }
  }
}
