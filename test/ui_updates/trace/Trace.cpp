// The C and Rust events use the same unbuffered stream. Allocation bookkeeping
// has no dynamic storage and never calls back into either screen owner.
#include <Memory.h>
#include <xp_ui_updates.h>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdarg>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <mutex>
#include <numeric>
#include <string>
#include <vector>

static void event(const char* format, ...) {
  va_list args;
  va_start(args, format);
  vprintf(format, args);
  va_end(args);
  putchar('\n');
}
extern "C" void mark(const char* kind, int a, int b, int c) { event("%s %d %d %d", kind, a, b, c); }
static void label(const char* kind, unsigned i, const char* text) {
  printf("%s %u ", kind, i);
  if (!text)
    putchar('-');
  else
    for (; *text; ++text) printf("%02x", static_cast<unsigned char>(*text));
  putchar('\n');
}
extern "C" void borrowed(const char* kind, unsigned i, const char* text) { label(kind, i, text); }

static const char* site = "string";
struct Tag {
  const char* old = site;
  explicit Tag(const char* next) { site = next; }
  ~Tag() { site = old; }
};
static void* blocks[1024];
static unsigned sequence, refuse;
static bool active;
static unsigned block(const void* p) {
  if (!p) return 0;
  for (unsigned i = 1; i <= sequence; ++i)
    if (blocks[i] == p) return i;
  return 0;
}

extern "C" void* acquire(size_t bytes, const char* kind, bool checked) {
  if (!active) return malloc(bytes ? bytes : 1);
  const auto id = ++sequence;
  assert(id < std::size(blocks));
  event("alloc %u %s %zu %d", id, kind, bytes, checked);
  if (id == refuse) {
    event("refused %u", id);
    // The native vector/string sites have no failure result. Stop at
    // that request instead of unwinding C++ through a Rust frame.
    if (!checked) {
      // Classify the fatal edge. The caller PC belongs to this link.
      event("abort %u %s PANIC (exception/abort) abort() was called at PC 0x... on core 0", id, kind);
      fflush(stdout);
      std::_Exit(86);
    }
    return nullptr;
  }
  auto* p = malloc(bytes ? bytes : 1);
  assert(p);
  blocks[id] = p;
  return p;
}
extern "C" void relinquish(void* p) {
  if (active && p) {
    const auto i = block(p);
    assert(i);
    event("free %u", i);
    blocks[i] = nullptr;
  }
  free(p);
}
void* operator new(size_t n) { return acquire(n, site, false); }
void* operator new[](size_t n) { return acquire(n, site, false); }
void* operator new(size_t n, const std::nothrow_t&) noexcept { return acquire(n, "canvas", true); }
void* operator new[](size_t n, const std::nothrow_t&) noexcept { return acquire(n, site, true); }
void operator delete(void* p) noexcept { relinquish(p); }
void operator delete[](void* p) noexcept { relinquish(p); }
void operator delete(void* p, size_t) noexcept { relinquish(p); }
void operator delete[](void* p, size_t) noexcept { relinquish(p); }

#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define CROSSPOINT_VERSION "2.1.0"
#define UI_10_FONT_ID 10
#define LOG_ERR(tag, ...) event(__VA_ARGS__)
static int depth;
using StaticSemaphore_t = std::recursive_mutex;
using SemaphoreHandle_t = StaticSemaphore_t*;
constexpr int portMAX_DELAY = -1;
static auto xSemaphoreCreateRecursiveMutexStatic(SemaphoreHandle_t m) { return m; }
static void xSemaphoreTakeRecursive(SemaphoreHandle_t m, int) {
  m->lock();
  event("lock %d", ++depth);
}
static void xSemaphoreGiveRecursive(SemaphoreHandle_t m) {
  assert(depth > 0);
  event("unlock %d", depth--);
  m->unlock();
}
static void vSemaphoreDelete(SemaphoreHandle_t) {
  assert(!depth);
  event("drop-mutex");
}

static bool bands;
struct Display {
  bool usesBandPath() { return bands; }
} display;
struct GfxRenderer {
  void* record = nullptr;
  void* owner = nullptr;
  void* presentationSource() { return record; }
  void forgetPresentation(void* p) {
    assert(record == p);
    event("forget");
    record = nullptr;
    owner = nullptr;
  }
  int getScreenWidth() { return 528; }
  int getScreenHeight() { return 792; }
  int getLineHeight(int) { return 21; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) { *t = *r = *b = *l = 2; }
  int clip[4]{};
  const int* getClipRect() { return clip; }
  void setClipRect(int x, int y, int w, int h) { event("clip %d %d %d %d", x, y, w, h); }
  void fillRect(int x, int y, int w, int h, bool) { event("fill %d %d %d %d", x, y, w, h); }
  bool drawUiScene(XpUiScene, const XpUiPaint*);
} renderer;
struct BaseTheme {
  static constexpr int PROGRESS_LABEL_GAP = 15;
};
struct UITheme {
  int listRowHeight = 40, listRowGap = 2, listInset = 3, listSidePadding = 8, listScrollWidth = 5, listRowRadius = 4;
  int listSelectionStyle = 0, listScrollSide = 0, listTitleBold = 0, topPadding = 8, headerHeight = 36,
      buttonHintsHeight = 30;
  int verticalSpacing = 6, contentSidePadding = 12, progressBarHeight = 16, optionPopupInnerPadding = 10;
  int optionPopupItemSpacing = 3, optionPopupDialogSideMargin = 16, optionPopupSelectionVPadding = 4;
  int popupCornerRadius = 6, popupFrameThickness = 1;
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  const UITheme& getMetrics() { return *this; }
};
struct Scale {
  int bodyFontId = 11, smallFontId = 12;
};
static Scale uiScaleSpec() { return {}; }
struct MappedInputManager {
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) { return {d, a, b, c}; }
  bool hasTouch() { return false; }
} mappedInputManager;
struct OtaUpdater {
  std::string getLatestVersion() const { return "9.9.9"; }
};
namespace freeink::ui {
struct ListItem {
  const char *label = nullptr, *subtitle = nullptr, *value = nullptr;
  int16_t actionValue = 0;
};
}  // namespace freeink::ui
namespace fui = freeink::ui;
struct UpdateCanvas;
static void remember_rows(UpdateCanvas*);
static void snapshot(UpdateCanvas*);
static void buffers(UpdateCanvas*);
#include "canvas.inc"

extern "C" void edge(UpdateCanvas* c) {
  c->forget();
  XpUiBuffer bank{};
  event("edge");
  xp_update_reserve(c, 128, &bank);
  xp_update_reserve(c, 129, &bank);
  event("edge-end");
}
static unsigned rowArena, rowStorage;
extern "C" void row_banks(UpdateCanvas* c) {
  event("banks %u %u", block(c->stringArena_.get()), block(c->rowItems_.data()));
}
static void remember_rows(UpdateCanvas* c) {
  rowArena = block(c->stringArena_.get());
  rowStorage = block(c->rowItems_.data());
}
static void check_rows(UpdateCanvas* c) {
  event("row-banks %u %u", rowArena, rowStorage);
  assert(rowArena == block(c->stringArena_.get()) && rowStorage == block(c->rowItems_.data()));
}
static void buffers(UpdateCanvas* c) {
  for (unsigned i = 0; i < 45; i++) label("label", i, c->labels[i]);
  for (unsigned i = 0; i <= 32; ++i) label("buffer", i, c->text(0x40000000u + i));
  label("unknown", 0, c->text(0xffffffffu));
  label("zero", 0, c->text(0));
}
static void snapshot(UpdateCanvas* c) {
  assert(depth);
  const auto& s = c->painting;
  buffers(c);
  event("cached %u %u %d", c->cachedPhase, unsigned(c->rowsDirty_.load()), c->paintedRowCount());
  if (s.kind != XP_UI_UPDATE_FONTS || (s.phase != 2 && s.phase != 3)) return;
  check_rows(c);
  int rows, families;
  xp_update_counts(c, s.phase, &rows, &families);
  event("counts %d %d", rows, families);
  for (int i = 0; i <= families; ++i) event("visible %d %d", i, xp_update_visible(c, i));
  for (int i = -1; i <= rows; ++i)
    event("special %d %d %d %d", i, xp_update_index(c, i), xp_update_all_missing(c, i), xp_update_all_newer(c, i));
  for (int i = 0; i < c->paintedRowCount(); ++i) {
    const auto& item = c->rowItems_[i];
    event("row %d %d", i, item.actionValue);
    label("storage", i, c->rowLabels_[i].c_str());
    for (unsigned j = 0; j < 4; ++j) label("cell", 4 * i + j, c->text(1 + 4 * i + j));
  }
}
extern "C" void catalogue(UpdateCanvas* c) {
  assert(depth);
  event("catalogue %zu %zu", c->families_.size(), c->scriptGroupLabels_.size());
  label("empty", 0, c->str(0));
  for (auto offset : c->scriptGroupLabels_) label("group", offset, c->str(offset));
  for (const auto& f : c->families_) {
    event("family %u %u %u %u %u %u %d %d", f.name, f.description, f.fileStart, f.fileCount, f.totalSize, f.scriptMask,
          f.installed, f.hasUpdate);
    label("name", f.name, c->str(f.name));
    label("description", f.description, c->str(f.description));
    for (unsigned j = 0; j < f.fileCount; ++j) {
      auto file = c->files_[f.fileStart + j];
      event("file %u %u %u", file.name, file.size, file.crc32);
      label("filename", file.name, c->str(file.name));
    }
  }
}
extern "C" void* xp_native_sleep_displayed() { return renderer.record; }
extern "C" bool xp_native_simple_current(void* record) {
  event("current %d", record == renderer.record);
  return record == renderer.record;
}
extern "C" void shown(UpdateCanvas* c, void* p, unsigned count) {
  assert(!depth && p == c->completed.record);
  renderer.record = p;
  renderer.owner = c;
  event("shown %u %u", count, block(c->commands.get()));
}
extern "C" void replace_source() {
  event("replace");
  renderer.owner = renderer.record = &renderer;
}
extern "C" void consume(UpdateCanvas* c, const XpUiCommand* commands, unsigned count) {
  assert(depth && c->commands && count <= c->capacity);
  event("consume %u %u", block(c->commands.get()), count);
  for (unsigned i = 0; i < count; ++i) {
    const auto& a = commands[i];
    event("command %u %u %d %d %d %d %d", a.kind, a.resource, a.font, a.rect.x, a.rect.y, a.rect.w, a.rect.h);
    if (a.resource && a.resource < 0x40000000u) check_rows(c);
    if (a.resource && a.resource < 0x80000000u) label("read", a.resource, c->text(a.resource));
  }
}
static const char* labels[45];
extern "C" const char* translation(size_t i) {
  assert(i < 45);
  return labels[i];
}
static bool paintOK;
bool GfxRenderer::drawUiScene(XpUiScene scene, const XpUiPaint* paint) {
  consume(static_cast<UpdateCanvas*>(paint->context), scene.commands, scene.command_count);
  return paintOK;
}
extern "C" void mode(bool recorded, bool ok) {
  bands = recorded;
  paintOK = ok;
}
extern "C" void cache_result(UpdateCanvas* c, unsigned ok, unsigned failed) {
  c->clearedCount = ok;
  c->failedCount = failed;
  event("cleared %u %u", ok, failed);
}
extern "C" void drive(const char*, const unsigned char*, size_t);
int main(int argc, char** argv) {
  assert(argc == 3);
  static unsigned char fixture[32768];
  const auto n = fread(fixture, 1, sizeof(fixture), stdin);
  assert(n < sizeof(fixture));
  refuse = unsigned(atoi(argv[2]));
  static char text[45][32];
  for (unsigned i = 0; i < 45; ++i) {
    snprintf(text[i], sizeof(text[i]), "label%u", i);
    labels[i] = text[i];
  }
  labels[17] = "Download All";
  labels[39] = "Update All";
  labels[16] = "Downloading";
  labels[11] = "Current version ";
  labels[27] = "New version ";
  event("abi %zu %zu %zu %zu", sizeof(UpdateCanvas), sizeof(XpUiCommand), sizeof(std::string), sizeof(fui::ListItem));
  active = true;
  drive(argv[1], fixture, n);
  active = false;
  assert(!depth);
  for (unsigned i = 1; i <= sequence; ++i) assert(!blocks[i]);
  event("end %u", sequence);
}
