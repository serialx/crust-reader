#include <FreeInkUICore.h>
#include <xp_epub_session.h>
#include <xp_page_paint.h>
#include <xp_theme_tokens.h>
#include <xp_ui_dictionary.h>
#include <xp_ui_home.h>
#include <xp_ui_koreader.h>
#include <xp_ui_text_settings.h>

#include <algorithm>
#include <array>
#include <functional>
#include <span>
#include <string>
#include <type_traits>
#include <vector>

#include "../../ui_runtime/app_leaves.h"
#include "../Attempts.h"

#define FREEINK_DRIVER_UC8253_X3 1
#define CONFIG_IDF_TARGET_ESP32C3 1
#define FREEINK_UC8253_RESIDENT_ONLY 1
constexpr int UI_12_FONT_ID = 31, UI_10_FONT_ID = 27, SMALL_FONT_ID = 21;
namespace fui = freeink::ui;
using attempts::planted;
int rotation;
struct Rect {
  int x, y, width, height;
};
struct PresentationSource {
  using Replay = void (*)(void*);
  void* owner;
  Replay replay;
};
struct GfxRenderer {
  PresentationSource receipt{};
  int getScreenWidth() const { return rotation & 1 ? 800 : 480; }
  int getScreenHeight() const { return rotation & 1 ? 480 : 800; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const {
    *t = 2 + rotation;
    *r = 7 + rotation;
    *b = 13 + rotation;
    *l = 19 + rotation;
  }
  void publishPresentation(void* owner, PresentationSource::Replay replay) {
    printf("publish %d\n", receipt.owner == owner);
    receipt = {owner, replay};
  }
  const PresentationSource* presentationSource() const { return receipt.owner ? &receipt : nullptr; }
  void forgetDirectPresentation(const void* owner) {
    printf("forget %d\n", receipt.owner == owner);
    if (receipt.owner == owner) receipt = {};
  }
} renderer;
auto* target = &renderer;
using HomeButtonAction = uint8_t;
struct MappedInputManager {
  enum class Button { NavPrevious, NavNext, Confirm, Back };
  enum class SwipeDir { None, Up, Down };
  bool touch = false;
  SwipeDir swipe{};
  uint8_t buttons = 0;
  fui::InputSnapshot snap{};
  static HomeButtonAction homeButtonAction() { return 0; }
  bool hasTouch() const { return touch; }
  bool wasPressed(Button b, HomeButtonAction h) const {
    printf("down %d %d\n", int(b), h);
    return buttons & (1 << int(b));
  }
  bool wasReleased(Button b, HomeButtonAction h) const {
    printf("up %d %d\n", int(b), h);
    return buttons & (1 << int(b));
  }
  SwipeDir wasSwipe() const { return swipe; }
  struct Labels {
    const char *btn1, *btn2, *btn3, *btn4;
  };
  Labels mapLabels(const char* a, const char* b, const char* c, const char* d) const {
    printf("map %s %s %s %s\n", a, b, c, d);
    return {d, b, a, c};
  }
} mappedInputManager;
auto* mapped = &mappedInputManager;
auto touchSnapshotFrom(const MappedInputManager& m) { return m.snap; }
namespace haptic_feedback {
void touchAction() { puts("haptic"); }
}  // namespace haptic_feedback
enum StrId { Caption, First, Second };
struct {
  const char* get(StrId i) const { return i == Caption ? "title" : i == First ? "one" : "two"; }
} I18N;
struct Input {
  enum { INPUT_PREVIOUS = 64, INPUT_NEXT = 128, INPUT_CONFIRM = 16, INPUT_BACK = 32 };
};
struct CrossPointSettings {
  enum UI_THEME { CLASSIC, ROUNDEDRAFF, LYRA, LYRA_3_COVERS, COVER_GRID };
  int uiTheme;
  bool showFileExtensions;
  struct Bar {
    uint8_t xtcMode, titleMode;
  } bar;
  Bar statusBarSpec() const { return bar; }
} SETTINGS;
namespace BoardConfig {
bool touch;
bool hasTouch() { return touch; }
}  // namespace BoardConfig
struct {
  bool icons;
  // Installation may disagree with the stored choice.
  uint8_t homeThemeKind() const { return planted("installed") ? 0 : 3; }
  bool showsFileIcons() const { return icons; }
} GUI;
struct Fonts {
  int smallFontId, bodyFontId;
};
Fonts uiScaleSpec() { return {48 + rotation, 56 + SETTINGS.uiTheme}; }
struct UITheme {
  int16_t topPadding = 6, headerHeight = 51, verticalSpacing = 11, buttonHintsHeight = 33, menuSpacing = 14,
          controlRadius = 5, listRowHeight = 52, listRowGap = 8, listInset = 16, listSidePadding = 22,
          listScrollWidth = 3, listRowRadius = 12, contentSidePadding = 28;
  uint8_t listSelectionStyle = 2, listScrollSide = 1, listTitleBold = 1;
  static UITheme& getInstance() {
    static UITheme t;
    return t;
  }
  const auto& getMetrics() const {
    puts("metrics");
    return *this;
  }
  int getStatusBarHeight() const { return 29 + rotation; }
  Rect getScreenSafeArea(const GfxRenderer& r, bool header, bool footer) const {
    return {4, header ? 69 : 3, r.getScreenWidth() - 17, r.getScreenHeight() - (footer ? 111 : 89)};
  }
  Rect getHeaderRect(const GfxRenderer& r, bool header, bool footer) const {
    return {9, header ? 12 : 0, r.getScreenWidth() - 20, footer ? 42 : 47};
  }
  static Rect getContentArea(const GfxRenderer& r) {
    return {7, 68, r.getScreenWidth() - 21, r.getScreenHeight() - 93};
  }
};
struct Tokens {
  int16_t minTouchSize = 22, rowHeight = 59, listRowGap = 4, listInset = 15, listSidePadding = 18,
          listSelectionStyle = 1, spaceXs = 3, spaceSm = 5, spaceMd = 8, spaceLg = 13;
  struct {
    bool bold;
  } bodyText;
  uint8_t listRowRadius = 9;
};
Tokens refreshSharedUiThemeTokens(int body) {
  printf("refresh %d\n", body);
  Tokens t{};
  if (rotation & 1) t.minTouchSize = 71;
  t.bodyText.bold = rotation & 2;
  return t;
}
#undef XP_APP_TEST
#include "reader.inc"

// Packed field bytes only. Do not compare the host ABI's implicit gaps.
template <class T>
void field(const T& t) {
  static_assert(std::has_unique_object_representations_v<T>);
  auto* bytes = reinterpret_cast<const unsigned char*>(&t);
  for (size_t i = 0; i < sizeof(t); ++i) printf("%02x", bytes[i]);
}
template <class... T>
void record(const char* name, const T&... values) {
  printf("%s ", name);
  (field(values), ...);
  puts("");
}
void listStyle(const XpUiListStyle& s) {
  record("list", s.area, s.screen, s.min_touch, s.font, s.row_height, s.row_gap, s.inset, s.padding, s.scroll_width,
         s.radius, s.selection, s.scroll_left, s.bold);
}
void layouts() {
  for (int theme = 0; theme < 5; ++theme)
    for (int flags = 0; flags < 16; ++flags) {
      printf("case M %d %d %d\n", rotation, theme, flags);
      SETTINGS.uiTheme = theme;
      SETTINGS.showFileExtensions = flags & 1;
      GUI.icons = flags & 2;
      BoardConfig::touch = flags & 4;
      mapped->touch = flags & 8;
      SETTINGS.bar = {uint8_t(flags % 3), uint8_t(flags % 4)};
      record("boot", xp_boot_metrics());
      XpUiSelectionLayout selection{};
      selection_layout(&selection);
      record("selection", selection);
      for (bool sync : {false, true}) {
        XpKoLayout ko{};
        if (!planted("skip-refresh") && !planted("late-refresh")) koLayout(nullptr, 13, sync);
        koLayout(&ko, 37, sync);
        if (planted("late-refresh") || planted("extra-refresh")) koLayout(nullptr, 13, sync);
        if (planted("header") && sync) ++ko.header.y;
        listStyle(ko.list);
        record("ko", ko.safe, ko.header, ko.small_font, ko.fixed_font, ko.header_bottom, ko.hints_height, ko.spacing,
               ko.space_xs, ko.space_sm, ko.space_md, ko.space_lg, ko.body_height, ko.small_height, ko.fixed_height,
               ko.touch, ko.has_device, ko.reserved);
      }
      XpUiFileLayout f{};
      bool icons = false, extensions = false;
      filesLayout(&f, &icons, &extensions);
      const auto& t = f.theme;
      record("files", t.screen, t.safe, t.body_font, t.small_font, t.title_font, t.fixed_title_font, t.help_font,
             t.row_min, t.row_gap, t.row_inset, t.row_padding, t.scroll_width, t.top_padding, t.header_height,
             t.spacing, t.tab_height, t.header_padding, t.space_sm, t.space_md, t.space_lg, t.row_radius, t.selection,
             t.scroll_left, t.title_bold, t.control_radius, t.sheet_radius, t.touch, t.orientation, f.hints_height,
             f.side_padding, f.replay_rows);
      printf("flags %d %d\n", icons, extensions);
      StatusLayout s{};
      status(&s);
      record("status", s);
      XpUiXtcLayout x{};
      chapters(&x, nullptr);
      listStyle(x.list);
      record("xtc", x.screen, x.safe, x.title_font, x.hint_font, x.top_padding, x.header_height, x.spacing,
             x.footer_style, x.touch);
      const char* hints[]{"A", "B", "C", "D"};
      chapters(nullptr, hints);
      for (auto* label : hints) puts(label);
      fileLabels(hints);
      for (auto* label : hints) puts(label);
    }
}

const auto& ops = XP_EPUB_OPTIONS;
using Source = ReaderOptionAccess::Source;
void label(XpAppText s) {
  printf("%zu ", s.len);
  for (size_t i = 0; i < s.len; ++i) printf("%02x", s.data[i]);
  puts("");
}
void hits(const OptionPopup* p) {
  auto& h = p->interactions;
  printf("build %zu %d %d\n", h.count(), int(h.overflowed()), h.data() == h.publishedData());
  printf("table %d %d %zu %d\n", int(p->uiReady.load()), h.activeIndex(), h.publishedCount(),
         int(h.publishedOverflowed()));
  for (size_t i = 0; i < h.publishedCount(); ++i) {
    auto& r = h.publishedData()[i];
    printf("hit %d %d %d %d %d %d %d %d %d\n", r.rect.x, r.rect.y, r.rect.width, r.rect.height, r.action, r.value,
           r.inputMask, int(r.state), r.focusOrder);
  }
}
void state(const OptionPopup* p) {
  int font = -1, first = -1;
  uint8_t orientation = 255;
  const auto* source = ops.source();
  printf("source %d %d\n", source && source->owner == p, bool(p->onSelectCallback));
  int pending = ops.unprepared(p, &font);
  int count = ops.visible(p, &first);
  int selection = ops.painted(p, &orientation);
  printf("widget %d %d %d %d %d %d %d %d %d %d %d %d\n", p->isActive(), ops.selection(p), count, first, pending, font,
         selection, orientation, p->visibleOptions.load(), p->followSelection.load(), p->pendingScroll.load(),
         ops.uiFont);
}
uint8_t pixels[48000];
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  puts("geometry");
  *out = {};
  out->glyphs = {pixels,
                 sizeof pixels,
                 480,
                 800,
                 60,
                 0,
                 800,
                 {0, 0, renderer.getScreenWidth(), renderer.getScreenHeight()},
                 uint8_t(rotation)};
  return 0;
}
extern "C" void xp_epub_test_options(const XpAppResources*, OptionPopup*, const ReaderOptionAccess*, bool);
// The app-test painter accepts live sources only. Supply the resident saved
// view through its callbacks. Use the native label, painted and viewport
// loans, with the same two-block lifetime and C-string boundary as saved.rs.
struct Saved {
  int selection, first, count;
  uint8_t orientation;
  std::unique_ptr<char[]> storage;
  std::array<const char*, 19> labels{};
  const OptionPopup* owner;
  XpAppText get(size_t i) const { return text(labels.at(i) ? labels[i] : ""); }
};
std::unique_ptr<Saved> capture(OptionPopup* p) {
  auto copy = makeUniqueNoThrow<Saved>();
  if (!copy) return {};
  copy->owner = p;
  copy->selection = ops.painted(p, &copy->orientation);
  copy->count = ops.visible(p, &copy->first);
  printf("capture %d %d %d %d\n", copy->selection, copy->orientation, copy->count, copy->first);
  int shown = 3 + std::clamp(copy->count - copy->first, 0, 16);
  size_t bytes = 0;
  for (int i = 0; i < shown; ++i) {
    int index = i < 3 ? i - 1 : copy->first + i - 1;
    auto item = ops.label(p, index);
    copy->labels[i] = item;
    printf("loan %d %d ", index, bool(item));
    label(copy->get(i));
    if (item) bytes += strlen(item) + 1;
  }
  copy->storage = makeUniqueNoThrow<char[]>(bytes);
  if (!copy->storage) return {};
  char* dst = copy->storage.get();
  for (auto& item : copy->labels)
    if (item) {
      size_t n = strlen(item) + 1;
      memcpy(dst, item, n);
      item = dst;
      dst += n;
    }
  puts("end label loans");
  return copy;
}
const Saved* replay;
bool activeFocus;
void draw(OptionPopup* p, bool message = false) {
  auto resources = appTestResources();
  resources.line_height = [](int) { return 23; };
  resources.text_width = [](XpAppText t, int font, uint8_t style) {
    printf("measure %d %d ", font, style);
    label(t);
    return int(t.len * 8);
  };
  resources.text_draw = [](const XpUiCommand* c, XpUiRect clip, XpAppText t) {
    record("draw", *c);
    record("clip", clip);
    label(t);
  };
  resources.theme_snapshot = [](XpAppTheme*, XpUiUtilityFacts* f) {
    *f = {};
    f->width = renderer.getScreenWidth();
    f->height = renderer.getScreenHeight();
    auto& m = f->metrics;
    m.body_font = UI_12_FONT_ID;
    m.popup_padding = 12;
    m.popup_gap = 5;
    m.selection_padding = 6;
    m.popup_radius = rotation & 1 ? 10 : 0;
    m.popup_border = 2;
    m.row_radius = rotation & 1 ? 8 : 0;
  };
  auto observed = ops;
  observed.begin = [](const Source* s, int16_t line, XpAppText* title, XpUiRect* safe) {
    if (replay) {
      assert(replay->owner == s->live);
      Source saved{s->live, replay, int16_t(replay->selection), s->title};
      int live = ops.begin(&saved, line, title, safe);
      printf("saved %d\n", live);
      record("saved bounds", *safe);
      *title = replay->get(s->title ? 0 : 2);
      return replay->count;
    }
    int n = ops.begin(s, line, title, safe);
    hits(s->live);
    printf("begin %d %d %d\n", line, n, s->title);
    if (n) {
      record("safe", *safe);
      label(*title);
    }
    return n;
  };
  observed.window = [](const Source* s, XpUiRect r, int n, int* selected) {
    // The app-test painter asks the host to read the current selection.
    if (replay) {
      *selected = replay->selection;
      return replay->first;
    }
    int current = xp_reader_popup_index(s->live);
    if (*selected < 0) *selected = current;
    int first = ops.window(s, r, n, *selected == current ? selected : nullptr);
    record("chrome", r);
    printf("window %d %d %d\n", first, n, *selected);
    return first;
  };
  observed.row = [](const Source* s, XpUiRect r, int i, bool focus, uint8_t* flags) {
    if (replay) {
      *flags = focus;
      return replay->get(3 + i - replay->first);
    }
    assert(i >= 0 && size_t(i) < s->live->optionCount());
    if (planted("shift")) ++r.y;
    auto t = ops.row(s, r, i, focus, flags);
    if (focus && *flags == 2) activeFocus = true;
    record("row bounds", r);
    label(t);
    printf("row %d %d %d\n", i, focus, *flags);
    hits(s->live);
    return t;
  };
  observed.publish = [](const OptionPopup* w) {
    if (replay) return;
    puts("publish hits");
    ops.publish(w);
    hits(w);
  };
  memset(pixels, 0x69, sizeof pixels);
  xp_epub_test_options(&resources, p, &observed, message);
  if (replay || popup_active(p))
    assert(std::any_of(std::begin(pixels), std::end(pixels), [](uint8_t b) { return b != 0x69; }));
  // Lossless runs of the geometry plane. Text has its own exact command transcript.
  printf("plane");
  for (size_t i = 0, j; i < sizeof pixels; i = j) {
    for (j = i + 1; j < sizeof pixels && pixels[j] == pixels[i]; ++j) {
    }
    printf(" %zu*%02x", j - i, pixels[i]);
  }
  puts("");
  if (!replay && popup_active(p))
    ops.commit(p, ops.selection(p), rotation, [](void* owner) { state(static_cast<OptionPopup*>(owner)); });
  state(p);
}
using Swipe = MappedInputManager::SwipeDir;
enum Touch { None, Press, Hold, Release };
void input(OptionPopup* p, int buttons, Touch touch = None, int x = -1, int y = -1, Swipe swipe = Swipe::None) {
  mapped->buttons = buttons;
  mapped->swipe = swipe;
  auto& s = mapped->snap;
  s = {};
  s.touchPressed = touch == Press;
  s.touchHeld = touch == Hold || touch == Press;
  s.touchReleased = touch == Release;
  s.touchX = x;
  s.touchY = y;
  XpEpubPopupInput out{};
  popup_input(p, 3, &out);
  printf("input %d %d %d %d %d %d %d %d\n", buttons, touch, x, y, int(swipe), out.consumed, out.changed, out.active);
  state(p);
}
uint8_t rowLabel(void*, uint32_t i, XpAppTextSink sink, void* dest) {
  char temp[96];
  int n = snprintf(temp, sizeof temp, "choice %u long enough to force a copy of this label", i);
  if (i == 2) temp[8] = 0;
  XpAppText value{reinterpret_cast<uint8_t*>(temp), i == 3 ? 0u : size_t(n)};
  printf("write %u ", i);
  label(value);
  auto ok = sink(dest, value);
  printf("end write %u %d %d\n", i, ok, i != 4);
  return ok && i != 4;
}
void choose(void* ctx, int index) {
  auto* p = static_cast<OptionPopup*>(ctx);
  printf("choose %d %d\n", index, popup_active(p));
  const char* labels[] = {"second dialog"};
  p->show("reopen", labels, 1, 0, [](int i) { printf("second %d\n", i); });
}
void show(OptionPopup* p, int n, int index) {
  popup_show(p, text("Reader confirmation and a long caption"), text("This message must be owned through the repaint."),
             n, index, rowLabel, nullptr, choose, p);
  state(p);
  for (int i = -1; i < n + 2; ++i) {
    auto* item = ops.label(p, i);
    printf("borrow %d %d ", i, bool(item));
    label(text(item ? item : ""));
    if (i >= 2) label(text(p->ownedStrings[i - 2]));
  }
}
void script(int n, int index) {
  std::unique_ptr<OptionPopup, decltype(popup_close)> owner(static_cast<OptionPopup*>(popup_open()), popup_close);
  auto* p = owner.get();
  if (!p) return;
  printf("open %zu %zu\n", sizeof(*p), alignof(OptionPopup));
  show(p, n, index);
  input(p, 0, Release, 3, 5);
  draw(p);
  if (!n) return;
  assert(ops.source());
  auto receipt = *ops.source();
  assert(receipt.owner == p);
  auto copy = capture(p);
  if (!copy) {
    puts("refused capture");
    state(p);
    hits(p);
    assert(ops.source() && ops.source()->owner == p);
    return;
  }
  input(p, 0, Release, -1, -1, Swipe::Up);
  draw(p);
  draw(p, true);
  input(p, 1);
  int selected = 0;
  Source previous{p, nullptr, 0, true};
  XpAppText title{};
  XpUiRect safe{};
  printf("previous loan %d ", ops.begin(&previous, 25, &title, &safe));
  label(title);
  int first = ops.window(&previous, safe, 1, planted("viewport") && n > 16 ? &selected : nullptr);
  printf("previous %d\n", first);
  hits(p);
  state(p);
  input(p, 0, Release, -1, -1, Swipe::Down);
  draw(p);
  assert(p->interactions.publishedCount() >= 2);
  auto row = p->interactions.publishedData()[std::min<size_t>(2, p->interactions.publishedCount() - 1)].rect;
  int x = row.x + row.width / 2, y = row.y + row.height / 2;
  input(p, 0, Press, x, y);
  input(p, 0, Hold, x, y);
  draw(p);
  input(p, 0, Release, x, y);
  int old = rotation;
  rotation = (rotation + 1) % 4;
  receipt.replay(receipt.owner);
  auto published = p->interactions.publishedData();
  replay = copy.get();
  printf("replay %d %d\n", replay->orientation, rotation);
  draw(p);
  replay = nullptr;
  assert(published == p->interactions.publishedData());
  hits(p);
  puts("release copy");
  copy.reset();
  rotation = old;
  draw(p);
  input(p, 8);
  show(p, n, -9);
  draw(p);
  assert(p->interactions.publishedCount());
  auto card = p->interactions.publishedData()[0].rect;
  input(p, 0, Press, card.x + 1, card.y + 1);
  input(p, 0, Release, card.x + 1, card.y + 1);
  input(p, 0, Release, 0, 0);
  show(p, n, n);
  if (!planted("missing-dismiss")) popup_dismiss(p);
  state(p);
  show(p, n, n);
  input(p, 2);
  input(p, 4);
  input(p, 4);
  popup_dismiss(p);
  state(p);
  popup_dismiss(p);
  state(p);
  if (planted("extra-input")) input(p, 0);
  input(p, 4);
  draw(p);
}

// Make both partial and full hit tables. The last slot is a clipped,
// minimum-size touch target, and an interrupted build must stay private.
void boundaries() {
  OptionPopup w;
  show(&w, 17, 0);
  draw(&w);
  auto* published = w.interactions.publishedData();
  Source live{&w, nullptr, -1, true};
  XpAppText title{};
  XpUiRect safe{};
  int selected = 0;
  assert(ops.begin(&live, 23, &title, &safe) == 17);
  ops.window(&live, safe, 16, &selected);
  for (int i = 0; i < 16; ++i) {
    XpUiRect rect{int16_t(i ? renderer.getScreenWidth() - 2 : -1), int16_t(i ? renderer.getScreenHeight() - 1 : 0), 3,
                  2};
    uint8_t state = 0;
    label(ops.row(&live, rect, i, i == 0, &state));
    printf("edge %d %d\n", i, state);
    assert(published == w.interactions.publishedData());
  }
  hits(&w);
  ops.publish(&w);
  hits(&w);
  assert(w.interactions.publishedCount() == 17 && !w.interactions.publishedOverflowed());
  input(&w, 0, Release, -1, -1, Swipe::Up);
  draw(&w);
  draw(&w);
  input(&w, 0, Release, -1, -1, Swipe::Down);
  draw(&w);
  renderer.forgetDirectPresentation(&w);
}
void embedded() {
  alignas(OptionPopup) unsigned char storage[sizeof(OptionPopup)];
  auto* p = reinterpret_cast<OptionPopup*>(storage);
  createFilePopup(p);
  printf("file construct %zu %zu\n", sizeof(storage), alignof(OptionPopup));
  auto destroy = [](OptionPopup* w) {
    renderer.forgetDirectPresentation(w);
    puts("file release");
    destroyFilePopup(w);
  };
  std::unique_ptr<OptionPopup, decltype(destroy)> owner(p, destroy);
  int chosen = -1;
  const char* names[] = {"open", "rename", "delete"};
  showFilePopup(p, "File subject with a long name.epub", names, 3, &chosen);
  draw(p);
  puts("file subject loan");
  label(text(ops.label(p, 0)));
  for (uint8_t mask : {64, 128, 128, 16, 32}) {
    bool changed = xp_selection_buttons(p, mask);
    printf("mask %d %d %d\n", mask, changed, chosen);
    state(p);
  }
  for (int mask = 0; mask < 16; ++mask) {
    bool confirmed = false;
    xp_selection_error(p, "Lookup failed", "Back", &confirmed);
    bool changed = xp_selection_buttons(p, mask << 4);
    printf("error %d %d %d\n", mask, changed, confirmed);
    state(p);
    p->dismiss();
  }
  StrId ids[] = {First, Second};
  p->show(Caption, ids, 2, 0, nullptr);
  draw(p);
  p->showMessage("Alert", "body", names, 3, 2, nullptr);
  draw(p, true);
  chosen = -1;
  showLibraryPopup(p, "Library", "A long title with a second line", names, 3, &chosen);
  draw(p);
  input(p, 2);
  printf("library before %d\n", chosen);
  input(p, 4);
  printf("library after %d\n", chosen);
}
void settings() {
  using namespace textsettings;
  alignas(TextStorage) unsigned char raw[sizeof(TextStorage)];
  void* widget = nullptr;
  storage(renderer, *mapped, 0, raw, &widget);
  assert(widget);
  auto* p = static_cast<OptionPopup*>(widget);
  printf("settings construct %zu %zu %d\n", sizeof(raw), alignof(TextStorage), widget == raw);
  auto destroy = [&](OptionPopup* w) {
    renderer.forgetDirectPresentation(w);
    puts("settings release");
    storage(renderer, *mapped, 1, raw, nullptr);
  };
  std::unique_ptr<OptionPopup, decltype(destroy)> owner(p, destroy);
  std::vector<std::string> options = {"small", "An extended label for settings", ""};
  p->show(Caption, std::move(options), 1, nullptr);
  for (unsigned i = 0; i < p->optionCount(); ++i) {
    printf("settings loan %u ", i);
    label(text(xp_settings_option(p, i)));
  }
  draw(p);
  input(p, 8);
}
int main(int argc, char** argv) {
  attempts::fault = argc > 1 ? argv[1] : nullptr;
  for (rotation = 0; rotation < 4; ++rotation) {
    layouts();
    for (int n : {0, 1, 16, 17, 33}) {
      printf("case P %d %d\n", rotation, n);
      attempts::observe(0, [&] { script(n, n - 1); });
      assert(!ops.source());
    }
    printf("case P clipped %d\n", rotation);
    attempts::observe(0, boundaries);
    printf("case P embedded %d\n", rotation);
    attempts::observe(0, embedded);
    printf("case P settings %d\n", rotation);
    attempts::observe(0, settings);
  }
  rotation = 0;
  assert(activeFocus);
  for (int owner : {0, 1, 2}) {
    auto run = [&] {
      if (owner == 1)
        embedded();
      else if (owner == 2)
        settings();
      else
        script(17, 14);
    };
    printf("case P attempts %d\n", owner);
    int total = attempts::observe(0, run);
    for (int i = 1; i <= total; ++i) {
      printf("case P refuse %d %d\n", owner, i);
      attempts::observe(i, run);
      assert(!ops.source());
    }
  }
}
