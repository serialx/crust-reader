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
  NavigationList(GfxRenderer&, const Receipt& receipt) : receipt(receipt) {}
  virtual ~NavigationList() = default;
  virtual bool rebuild(DetachedRows&) = 0;
  static void handoff(GfxRenderer&, NavigationList* next) { held.reset(next); }
  static inline std::unique_ptr<NavigationList> held;

 protected:
  Receipt receipt;
};
bool describeLibraryLeaf(const XpUiCommand&, const char*, SleepListLeaf&) { return false; }
bool freezeLibraryHeader(ListBandPresentation&, const XpUiCommand&, XpUiRect, const char*, XpLibraryHeader&) {
  abort();
}

#include "native.inc"

extern "C" void* xp_native_simple_band_prepare(XpSimpleScreen screen, const void*, size_t length,
                                               const XpUiScene* scene, const XpUiPaint*, void* operands) {
#include "loan.inc"
  abort();
}
using Replay = PresentationSource::Replay;
extern "C" Replay stored();
extern "C" void complete(void*, uint8_t, bool, bool, uint16_t, const XpUiCommand*, const char**, const uint8_t*);

static const uint8_t service = 7;
static const char* labels[8];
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
// The combined commands live only for this call, as in the reader command arena.
static unsigned rebuilds;
extern "C" void* underlay(const void* owner, uint16_t count, void* delivery) {
  assert(owner == labels);
  if (count != 2) return nullptr;
  ++rebuilds;
  XpUiCommand arena[4];
  std::copy(std::begin(commands), std::end(commands), arena);
  XpUiScene scene{arena, nullptr, nullptr, 1, 4};
  auto args = resources(XP_UI_READER_MENU, nullptr);
  args.delivery = delivery;
  args.overlay_count = count;
  const bool ready = deliverReaderList(scene, {}, args);
  memset(arena, 0xa5, sizeof(arena));
  return ready ? &rebuilds : nullptr;
}

alignas(8) static uint8_t slot[256];
static void use(void*, PresentationRows&) { note("visit"); }

static bool publish(uint8_t kind, bool percent, bool empty) {
  renderer.current = nullptr;
  memset(slot, 0xa5, sizeof(slot));
  XpUiScene scene{commands, nullptr, nullptr, 1, 4};
  ListBandPresentation frame(renderer, scene);
  auto args = resources(kind, slot);
  args.flags = empty;
  args.overlay_count = percent ? 2 : 0;
  if (!prepareReaderList(frame, scene, {}, args)) return false;
  complete(slot, kind, percent, empty, percent ? 2 : 4, commands, labels, &service);
  renderer.current = reinterpret_cast<PresentationSource*>(slot);
  return true;
}

static void refuse(const PresentationSource& source) {
  attempts = 0;
  assert(!source.replay(nullptr, use, nullptr, nullptr, false));
  assert(!source.replay(slot, nullptr, nullptr, nullptr, false));
  assert(!source.replay(slot, use, nullptr, &output, true));
  assert(!attempts && !output);
}

static void check(uint8_t kind, bool percent, bool empty) {
  deny = attempts = 0;
  scenario.clear();
  labels[1] = "Header";
  std::string row = "Row";
  labels[2] = row.c_str();
  assert(publish(kind, percent, empty));
  const auto& source = *renderer.current;
  assert(source.owner == slot && source.replay == stored());
  refuse(source);

  // A live visit resolves the labels again, in the painted order.
  trace.clear();
  assert(source.withPresentationRows(use, nullptr));
  assert(noted("Header", 1) && noted("Row") && noted("Back") && noted("visit"));
  assert(noted(empty ? "" : kind == XP_UI_READER_END ? "Open" : "Select"));
  assert(noted("space", percent ? 3 : 1) == (kind == XP_UI_READER_MENU));
  assert(noted("bookmarks") == (kind == XP_UI_READER_BOOKMARKS));
  row = "New";
  labels[2] = row.c_str();
  trace.clear();
  assert(source.withPresentationRows(use, nullptr) && noted("New") && !noted("Row"));

  // One frozen plan has no operands to rebuild from.
  assert(source.captureDetachedRows(output) && !output.canReleasePixels());
  output.reset();

  // The repeatable copy owns its commands and strings.
  attempts = 0;
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
  const int copies = attempts;
  assert(copies > 1 && output.releasePixels());
  row = "Bad";
  const auto saved = commands[2];
  commands[2].kind = 0xff;
  trace.clear();
  assert(output.prepare() && noted("New") && !noted("Bad"));
  output.reset();
  commands[2] = saved;

  // Any refused repeatable copy becomes one frozen plan, never an empty result.
  for (deny = 1; deny <= copies; ++deny) {
    attempts = 0;
    trace.clear();
    assert(source.captureDetachedRows(output, true));
    assert(!output.canReleasePixels() && attempts > deny && noted("Bad"));
    output.reset();
  }
  // Neither form fits.
  deny = 1;
  attempts = 0;
  assert(!source.withPresentationRows(use, nullptr));
  attempts = 0;
  assert(!source.captureDetachedRows(output));
  deny = 0;
  labels[2] = nullptr;
  assert(!source.withPresentationRows(use, nullptr) && !source.captureDetachedRows(output, true) && !output);
  labels[2] = row.c_str();
  scenario = "digest";
  assert(!source.withPresentationRows(use, nullptr) && !source.captureDetachedRows(output));
  scenario.clear();

  // Native navigation reads the receipt and the kind of the same record.
  assert(!xp_native_reader_list_handoff(commands, nullptr));
  assert(xp_native_reader_list_handoff(slot, nullptr) && NavigationList::held->rebuild(output));
  assert(navigationKind == kind);
  NavigationList::held.reset();
}

// Files keeps its native record behind the same delivery.
static void files() {
  deny = 0;
  auto args = resources(0xff, slot);
  args.replay = nullptr;
  args.labels = {labels, nullptr, [](const void*, const void*, uint32_t handle, uint8_t) -> const char* {
                   return labels[handle & 0xff];
                 }};
  renderer.current = nullptr;
  XpUiScene scene{commands, nullptr, nullptr, 1, 4};
  ListBandPresentation frame(renderer, scene);
  assert(prepareReaderList(frame, scene, {}, args));
  renderer.current = reinterpret_cast<PresentationSource*>(slot);
  const auto& source = *renderer.current;
  assert(source.replay != stored() && source.withPresentationRows(use, nullptr));
  attempts = 0;
  assert(source.captureDetachedRows(output, true) && output.canReleasePixels());
  const int copies = attempts;
  output.reset();
  for (deny = 1; deny <= copies; ++deny) {
    attempts = 0;
    assert(source.captureDetachedRows(output, true) && !output.canReleasePixels());
    output.reset();
  }
  deny = 0;
}

int main() {
  commands[0].kind = XP_UI_CLEAR;
  for (int i = 1; i < 4; ++i)
    commands[i].kind = XP_UI_TEXT_HANDLE, commands[i].generation = 1, commands[i].resource = i;
  commands[1].resource = XP_UI_READER_HEADER;
  commands[3].resource = XP_UI_READER_FOOTER;
  for (uint8_t kind :
       {XP_UI_READER_MENU, XP_UI_READER_CHAPTERS, XP_UI_READER_BOOKMARKS, XP_UI_READER_CLIPPINGS, XP_UI_READER_END})
    check(kind, false, false);
  check(XP_UI_READER_BOOKMARKS, false, true);
  assert(!rebuilds);
  check(XP_UI_READER_MENU, true, false);
  assert(rebuilds);
  files();
  // A count outside the rebuilt overlay is refused before any row is lent.
  complete(slot, XP_UI_READER_MENU, true, false, 3, nullptr, labels, &service);
  assert(!renderer.current->withPresentationRows(use, nullptr));
  scenario = "collect";
  assert(!publish(XP_UI_READER_MENU, false, false) && !renderer.current);
}
