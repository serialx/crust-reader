// The native saved dialog against the Rust painter of the same copy.
// check.py extracts the native text with ../h7/check.py.
#include <FreeInkUI.h>
#include <Memory.h>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdio>
#include <string>
#include <vector>

struct GfxRenderer {};
static GfxRenderer renderer;
struct Rect {};
using Trace = std::vector<std::string>;
static Trace native, rust;

namespace freeink::ui {
static Rect safe;
static uint8_t radius;
static bool invertFill;
static int border;
static int16_t measure(const char* s, bool bold) {
  int width = 0;
  // A continuation byte has a width too, so a split code point is not hidden.
  for (; *s; ++s) width += (*s & 0xc0) == 0x80 ? 4 : *s == 'i' ? 3 : *s == ' ' ? 4 : 7 + bold;
  return width;
}
static std::string line(const char* op, Rect r, int paint, int a, int b, const char* s = "") {
  char out[400];
  snprintf(out, sizeof out, "%s %d %d %d %d paint%d %d %d %s", op, r.x, r.y, r.width, r.height, paint, a, b, s);
  return out;
}
// A centered text keeps its rectangle. A placed line has only its origin.
static std::string label(Rect r, bool white, bool bold, bool centered, int lines, const char* s) {
  if (!centered) r.width = r.height = 0;
  return line(bold ? "bold" : "text", r, white, centered, centered ? lines : 1, s);
}
struct GfxRendererTarget : DrawTarget {
  static constexpr FontId FONT_BODY = 1;
  DeviceContext deviceContext() const { return {320, 800}; }
  Size measureText(FontId, const char* s, TextStyle style) const override { return {measure(s, style.bold), 16}; }
  int16_t lineHeight(FontId) const override { return 16; }
  static int ink(Paint p) { return p.kind == PaintKind::Dither ? 2 : p.color == Color::White ? 1 : 0; }
  void fill(Rect r, Paint p, uint8_t radius = 0, uint8_t = CornersAll) override {
    native.push_back(line("fill", r, ink(p), radius, 0));
  }
  void stroke(Rect r, Paint p, uint8_t width, uint8_t radius, uint8_t) override {
    native.push_back(line("stroke", r, ink(p), radius, width));
  }
  void text(Rect r, const char* s, TextStyle style) override {
    if (!*s) return;
    const bool centered = style.align == TextAlign::Center;
    native.push_back(label(r, style.color == Color::White, style.bold, centered, style.maxLines, s));
  }
  void line(Point, Point, uint8_t, Paint) override { abort(); }
  void triangle(Point, Point, Point, Paint) override { abort(); }
  void bitmap(Rect, BitmapRef, BitmapMode, Paint, Rotation) override { abort(); }
  using Base = DrawTarget;
  static std::string line(const char* op, Rect r, int p, int a, int b) { return freeink::ui::line(op, r, p, a, b); }
};
}  // namespace freeink::ui
namespace fui = freeink::ui;
#include "../../../src/components/OptionDialogPaint.h"
static void paintOptionHints(GfxRenderer&) {}
static fui::GfxRendererTarget makeUiTarget(const GfxRenderer&) { return {}; }
static fui::ThemeTokens refreshSharedUiThemeTokens(fui::GfxRendererTarget&) {
  fui::ThemeTokens t{};
  t.listSelectionStyle = fui::invertFill ? fui::SelectionStyle::InvertFill : fui::SelectionStyle::LightPill;
  t.listRowRadius = fui::radius;
  return t;
}
// The numbers of the facts in saved.rs.
struct UITheme {
  int optionPopupInnerPadding = 11, optionPopupItemSpacing = 5, popupFrameThickness = fui::border,
      popupCornerRadius = 10, optionPopupSelectionVPadding = 6, optionPopupDialogSideMargin = 9;
  static UITheme getInstance() { return {}; }
  UITheme getMetrics() const { return *this; }
  fui::Rect getScreenSafeArea(const GfxRenderer&, bool, bool) const { return fui::safe; }
};
class SavedOptionDialog;
class OptionPopup {
 public:
  static constexpr int MAX_OPTIONS = 16, ACTION_CHROME = 2, ACTION_OPTION = 1;
  std::string title, headline, message;
  std::vector<std::string> ownedStrings;
  mutable int firstOption = 0, visibleOptions = 0;
  mutable std::atomic<int> pendingScroll{0}, selectedIndex{0};
  mutable std::atomic<bool> followSelection{true}, uiReady{false};
  mutable fui::InteractionBuffer<17> interactions;
  void paintFrozen(GfxRenderer&, int) const;
#include "widget.inc"
};
template <class T, class... Args>
std::unique_ptr<T> allocate(Args... args) {
  return makeUniqueNoThrow<T>(args...);
}
#include "saved.inc"

struct Facts {
  fui::Rect safe;
  int32_t radius, invertFill, border;
};
extern "C" bool p33_paint(const SavedOptionDialog*, int selection, const Facts*);
extern "C" void p33_shape(const int16_t* r, int paint, int radius, int width) {
  rust.push_back(fui::line(width ? "stroke" : "fill", {r[0], r[1], r[2], r[3]}, paint, radius, width));
}
extern "C" void p33_text(const int16_t* r, int paint, bool bold, bool centered, int lines, const char* s) {
  if (*s) rust.push_back(fui::label({r[0], r[1], r[2], r[3]}, paint, bold, centered, lines, s));
}
extern "C" int p33_measure(const char* s, int bold) { return fui::measure(s, bold); }

int main() {
  const std::string words = "Remove this very long title from Recent Books and also from every other list on the card";
  const std::string texts[] = {"",
                               "Book",
                               " two  words \n\n last",
                               words,
                               "Unbreakable" + std::string(260, 'w') + " end",
                               "한국어 제목이 여러 줄로 나뉘는 경우를 확인하는 아주 긴 문장 하나이며 마지막 줄에서 "
                               "생략 부호가 붙어야 하는 길이"};
  unsigned cases = 0, scrolled = 0, clipped = 0;
  for (const auto& title : texts)
    for (const auto& subject : texts)
      for (const auto& body : texts)
        for (int count : {1, 3, 22})
          for (unsigned variant = 0; variant < 6; ++variant) {
            fui::safe = {int16_t(variant * 3), 6, int16_t(variant & 1 ? 311 : 480), int16_t(variant & 2 ? 260 : 790)};
            fui::invertFill = variant != 3;
            fui::radius = variant < 4 ? variant * 4 : 0;
            fui::border = variant == 5 ? 0 : 2;
            OptionPopup popup;
            popup.title = title;
            popup.headline = subject;
            popup.message = body;
            for (int i = 0; i < count; ++i)
              popup.ownedStrings.push_back(i == 4 ? "" : i == 5 ? words : "row" + std::to_string(i));
            popup.firstOption = count == 22 ? int(variant) : 0;
            const int selection = count == 1 ? 0 : popup.firstOption + 1;
            popup.selectedIndex = selection;
            // The live paint settles the window, as before each copy.
            popup.paintFrozen(renderer, selection);
            const Trace live = std::move(native);
            native.clear();
            rust.clear();
            const auto saved = SavedOptionDialog::capture(popup);
            assert(saved);
            for (auto* s : {&popup.title, &popup.headline, &popup.message}) *s = "edited";
            popup.ownedStrings.assign(count, "edited");
            saved->paint(renderer, selection);
            assert(native == live);
            const Facts facts{fui::safe, fui::radius, fui::invertFill, fui::border};
            const bool painted = p33_paint(saved.get(), selection, &facts);
            if (!painted || rust != native) {
              printf("case %u, painted %d\n", cases, painted);
              for (size_t i = 0; i < std::max(rust.size(), native.size()); ++i) {
                const auto n = i < native.size() ? native[i] : "-", r = i < rust.size() ? rust[i] : "-";
                if (n != r) printf("native %s\nrust   %s\n", n.c_str(), r.c_str());
              }
              return 1;
            }
            ++cases;
            scrolled += popup.firstOption > 0;
            for (const auto& s : rust) clipped += s.find("…") != std::string::npos;
            native.clear();
          }
  assert(scrolled > 100 && clipped > 100);
  printf("Matched %u saved dialogs with the native painter\n", cases);
}
