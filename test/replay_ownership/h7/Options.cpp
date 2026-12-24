#include <FreeInkUI.h>
#include <Memory.h>

#include <algorithm>
#include <cassert>
#include <cstdio>
#include <string>

#include "../h4/Layout.h"

extern "C" bool h4_visit(const PresentationSource*, PresentationSource::Use, void*);
extern "C" void h4_take(DetachedRows* rows, void** owner, const DetachedRows::Operations** ops) {
  rows->take(*owner, *ops);
}

struct GfxRenderer {};
static GfxRenderer renderer;
struct Rect {};
static void paintOptionHints(GfxRenderer&) { puts("hints"); }

namespace freeink::ui {
static Rect safe, clip;
static bool rounded;
static bool record(Rect r, const char* op, Color color, int radius, int width, const char* label = "") {
  int x = std::max(r.x, clip.x), y = std::max(r.y, clip.y);
  int w = std::min(r.right(), clip.right()) - x, h = std::min(r.bottom(), clip.bottom()) - y;
  if (w <= 0 || h <= 0) return false;
  printf("%d %d %d %d %s %d %d %d %s\n", x, y, w, h, op, int(color), radius, width, label);
  return true;
}
struct GfxRendererTarget : DrawTarget {
  static constexpr FontId FONT_BODY = 1;
  DeviceContext deviceContext() const { return {320, 800}; }
  Size measureText(FontId, const char* s, TextStyle) const override { return {int16_t(6 * strlen(s)), 16}; }
  int16_t lineHeight(FontId) const override { return 16; }
  void fill(Rect r, Paint p, uint8_t radius = 0, uint8_t = CornersAll) override {
    record(r, p.kind == PaintKind::Dither ? "dither" : "fill", p.color, radius, 0);
  }
  void stroke(Rect r, Paint p, uint8_t width, uint8_t radius, uint8_t) override {
    record(r, "stroke", p.color, radius, width);
  }
  void text(Rect r, const char* s, TextStyle style) override {
    // The test face lacks the star. Its built-in fallback is per glyph.
    if (!record(r, style.bold ? "bold" : "text", style.color, 0, style.maxLines, s)) return;
    if (const auto* missing = strstr(s, "★"))
      printf("primary %.*s\nbuiltin ★\nprimary %s\n", int(missing - s), s, missing + strlen("★"));
  }
  void line(Point, Point, uint8_t, Paint) override { abort(); }
  void triangle(Point, Point, Point, Paint) override { abort(); }
  void bitmap(Rect, BitmapRef, BitmapMode, Paint, Rotation) override { abort(); }
};
}  // namespace freeink::ui
namespace fui = freeink::ui;
#include "../reference/OptionDialogPaint.h"
static fui::GfxRendererTarget makeUiTarget(const GfxRenderer&) { return {}; }
static fui::ThemeTokens refreshSharedUiThemeTokens(fui::GfxRendererTarget&) {
  fui::ThemeTokens t{};
  t.listSelectionStyle = fui::SelectionStyle::InvertFill;
  t.listRowRadius = fui::rounded ? 8 : 0;
  return t;
}
struct UITheme {
  int optionPopupInnerPadding = 12, optionPopupItemSpacing = 5, popupFrameThickness = 2, popupCornerRadius = 10,
      optionPopupSelectionVPadding = 6, optionPopupDialogSideMargin = 8;
  static UITheme getInstance() { return {}; }
  UITheme getMetrics() const { return *this; }
  fui::Rect getScreenSafeArea(const GfxRenderer&, bool, bool) const { return fui::safe; }
};

class OptionPopup {
 public:
  static constexpr int MAX_OPTIONS = 16, ACTION_CHROME = 2, ACTION_OPTION = 1;
  std::string title = "Options", headline = "Book", message = "Choose";
  std::vector<std::string> ownedStrings;
  mutable int firstOption = 2, visibleOptions = 0;
  mutable std::atomic<int> pendingScroll{0}, selectedIndex{6};
  mutable std::atomic<bool> followSelection{true}, uiReady{false}, active{true};
  mutable fui::InteractionBuffer<17> interactions;
  void paintFrozen(GfxRenderer&, int) const;
#include "widget.inc"
};
static int deny, attempts;
template <class T, class... Args>
std::unique_ptr<T> allocate(Args... args) {
  if (++attempts == deny) return {};
  return makeUniqueNoThrow<T>(args...);
}
class SavedOptionDialog;
#include "popup.inc"
#include "saved.inc"

static void proposal(unsigned index, const OptionPopup* last, const OptionPopup& widget) {
  struct Receipt {
    Popup popups[2]{};
  } receipt;
  auto* original = &receipt;
  if (index) {
    auto& tail = receipt.popups[index - 1];
    tail.kind = last ? Popup::Kind::Options : Popup::Kind::Message;
    if (last) tail.options = last;
  }
  const Rect bounds{};
  PopupRequest request{nullptr, bounds, 3, nullptr, &widget};
  Popup next{};
#include "proposal.inc"
  assert(next.kind == Popup::Kind::Options && next.options == &widget && next.value == 3);
  printf("slot %d\n", index < 2 ? int(index) : -1);
}

static void live(const OptionPopup& popup, int selection) {
  const Rect bounds{};
  PopupRequest request{nullptr, bounds, selection, nullptr, &popup};
  PresentationSource source{nullptr, [](void*, PresentationSource::Use use, void* context, DetachedRows*, bool) {
                              PresentationRows rows{nullptr, [](void*, uint8_t*, int, int) { return false; },
                                                    [](void*, const PopupRequest& p) {
                                                      p.options->paintFrozen(renderer, p.progress);
                                                      return true;
                                                    }};
                              use(context, rows);
                              return true;
                            }};
  assert(h4_visit(
      &source, [](void* p, PresentationRows& rows) { assert(rows.popup(rows.owner, *static_cast<PopupRequest*>(p))); },
      &request));
}

int main() {
  OptionPopup a, b;
  proposal(0, nullptr, a);
  proposal(1, &a, a);
  proposal(1, &a, b);
  proposal(2, &a, a);
  proposal(2, &a, b);
  proposal(2, nullptr, a);
  for (bool pill : {false, true}) {
    fui::rounded = pill;
    for (int16_t height : {200, 800}) {
      fui::safe = {8, 6, 300, height};
      fui::clip = {0, 0, 320, 800};
      std::unique_ptr<SavedOptionDialog> saved;
      {
        OptionPopup popup;
        popup.ownedStrings.reserve(22);
        for (int i = 0; i < 22; ++i) popup.ownedStrings.push_back(i == 3 ? "a★b" : "row" + std::to_string(i));
        live(popup, 3);
        for (deny = 1; deny <= 2; ++deny) {
          attempts = 0;
          assert(!SavedOptionDialog::capture(popup) && attempts == deny);
        }
        deny = 0;
        saved = SavedOptionDialog::capture(popup);
        assert(saved);
        popup.ownedStrings[3] = "edited";
        live(popup, 6);
        assert(!popup.uiReady);
      }
      saved->paint(renderer, 3);
      fui::clip = {60, 40, 174, 110};
      saved->paint(renderer, 3, false);
      fui::clip = {0, 0, 320, 800};
      OptionPopup single;
      single.title.clear();
      single.headline.clear();
      single.ownedStrings = {"OK"};
      single.firstOption = single.selectedIndex = 0;
      single.paintFrozenDialog(renderer, 0);
      saved = SavedOptionDialog::capture(single);
      assert(saved);
      single.message.clear();
      saved->paint(renderer, 0, false);
    }
  }
}
