// The production list delivery over H9's allocator, renderer and pixels. The includer
// supplies the two Library leaf functions.
#pragma once
#include <xp_library_physical.h>
#include <xp_simple_screen.h>
#include <xp_ui_home.h>
#include <xp_ui_reader_chrome.h>
#include <xp_ui_utility.h>

#include <optional>
#include <vector>

#include "fixture.inc"

static std::vector<std::string> trace;
extern "C" void note(const char* name, int value) { trace.push_back(std::string(name) + " " + std::to_string(value)); }
static bool noted(const char* name, int value = 0) {
  return std::find(trace.begin(), trace.end(), std::string(name) + " " + std::to_string(value)) != trace.end();
}

struct Rect {
  int x, y, width, height;
};
enum class UIIcon { Bookmark };
struct UITheme {
  static UITheme& getInstance() {
    static UITheme theme;
    return theme;
  }
  Rect getHeaderRect(GfxRenderer&, bool, bool) { return {1, 2, 3, 4}; }
  static UIIcon getFileIcon(const char*) { return UIIcon::Bookmark; }
};
struct {
  void drawHelpText(GfxRenderer&, Rect, const char* text) { note(text); }
} GUI;
static const uint8_t bits[128]{};
static freeink::ui::BitmapRef listIconFor(UIIcon, int = 24) { return {bits, 32, 32}; }
static constexpr int icon_trash_2_24 = 0;
namespace freeink::ui {
BitmapRef bitmapFromIcon(int) { return {bits, 24, 24}; }
}  // namespace freeink::ui
static constexpr int UI_10_FONT_ID = 10;
enum { STR_BACK, STR_SELECT, STR_OPEN, STR_DIR_UP, STR_DIR_DOWN };
static const char* tr(int id) {
  static const char* names[]{"Back", "Select", "Open", "Up", "Down"};
  return names[id];
}
struct Hints {
  const char *btn1, *btn2, *btn3, *btn4;
};
struct {
  Hints mapLabels(const char* a, const char* b, const char* c, const char* d) { return {a, b, c, d}; }
  Hints mapDirectionalLabels(const char* a, const char* b, const char* c, const char* d, const char*, const char*) {
    return {a, b, c, d};
  }
} mappedInputManager;
struct RowCuts {
  void read(const XpUiCommand*, unsigned) {}
};
class NavigationList {
 public:
  using Receipt = ListBandPresentation::Receipt;
  struct Kind {
    bool (*rebuild)(NavigationList&, DetachedRows&);
    void (*destroy)(NavigationList*);
  };
  struct Destroy {
    void operator()(NavigationList* kept) const { kept->kind.destroy(kept); }
  };
  NavigationList(const Kind& kind, GfxRenderer&, const Receipt& receipt) : kind(kind), receipt(receipt) {}
  bool rebuild(DetachedRows& rows) { return kind.rebuild(*this, rows); }
  static void handoff(GfxRenderer&, NavigationList* next) { held.reset(next); }
  static inline std::unique_ptr<NavigationList, Destroy> held;

 protected:
  template <class Origin>
  static void destroy(NavigationList* kept) {
    delete static_cast<Origin*>(kept);
  }
  template <class Origin>
  static constexpr Kind kindOf(bool (*rebuild)(NavigationList&, DetachedRows&)) {
    return {rebuild, destroy<Origin>};
  }
  const Kind& kind;
  Receipt receipt;
};
bool describeLibraryLeaf(const XpUiCommand&, const char*, SleepListLeaf&);
bool freezeLibraryHeader(ListBandPresentation&, const XpUiCommand&, XpUiRect, const char*, XpLibraryHeader&);

#include "native.inc"

extern "C" void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void*, size_t length,
                                               const XpUiScene* scene, const XpUiPaint*, void* operands) {
#include "loan.inc"
  abort();
}
using Replay = PresentationSource::Replay;
extern "C" Replay stored();

static const char* labels[64];
static XpUiCommand commands[4];
static uint8_t navigationKind;
extern "C" void xp_app_reader_list_navigation_drop(void*) { note("navigation-drop"); }
extern "C" bool xp_app_reader_list_navigation_rows(const void*, void* request) {
  navigationKind = static_cast<XpReaderListDelivery*>(request)->labels.kind;
  assert(!static_cast<XpReaderListDelivery*>(request)->labels.repeat);
  return true;
}

static XpReaderListResources resources(uint8_t kind, void* slot) {
  XpReaderListResources args{};
  args.kind = kind;
  args.storage = slot;
  args.replay = stored();
  args.text = [](void*, uint32_t handle) -> const char* { return labels[handle & 0xff]; };
  return args;
}

alignas(8) static uint8_t slot[256];
static void use(void*, PresentationRows&) { note("visit"); }

static void refuse(const PresentationSource& source) {
  attempts = 0;
  assert(!source.replay(nullptr, use, nullptr, nullptr, false));
  assert(!source.replay(slot, nullptr, nullptr, nullptr, false));
  assert(!source.replay(slot, use, nullptr, &output, true));
  assert(!attempts && !output);
}
