// The native painter of a widget and of its copy against the Rust painter and the Rust copy.
// check.py extracts the native text with ../h7/check.py and the shipping ReaderOptionAccess.
#include <FreeInkUI.h>
#include <Memory.h>
#include <xp_app.h>

#include <algorithm>
#include <atomic>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <vector>

struct GfxRenderer {
  int getScreenWidth() const { return 320; }
  int getScreenHeight() const { return 800; }
};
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
#include "../reference/OptionDialogPaint.h"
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
  mutable std::atomic<bool> followSelection{true}, uiReady{false}, active{true};
  mutable fui::InteractionBuffer<17> interactions;
  bool isActive() const { return active; }
  void paintFrozen(GfxRenderer&, int) const;
#include "widget.inc"
};
template <class T, class... Args>
std::unique_ptr<T> allocate(Args... args) {
  return makeUniqueNoThrow<T>(args...);
}
#include "saved.inc"

static XpAppText text(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
static void refreshSharedUiThemeTokens(int line) { assert(line == 16); }
struct ReaderOptionAccess {
  struct Source {
    OptionPopup* live;
    const void* saved;
    int16_t selection;
    bool title;
  };
#include "access.inc"
};
extern "C" {
int32_t xp_reader_popup_index(const OptionPopup* popup) { return ReaderOptionAccess::current(popup); }
extern const struct {
  int32_t (*begin)(const ReaderOptionAccess::Source*, int16_t, XpAppText*, XpUiRect*);
  int32_t (*window)(const ReaderOptionAccess::Source*, XpUiRect, int32_t, int32_t*);
  XpAppText (*row)(const ReaderOptionAccess::Source*, XpUiRect, int32_t, bool, uint8_t*);
  const char* (*label)(const void*, uint32_t);
  int32_t (*visible)(const OptionPopup*, int32_t*);
} XP_EPUB_OPTIONS{ReaderOptionAccess::start, ReaderOptionAccess::open, ReaderOptionAccess::hit,
                  ReaderOptionAccess::borrow, ReaderOptionAccess::viewport};
}

struct Facts {
  fui::Rect safe;
  int32_t radius, invertFill, border;
};
class RustCopy;
extern "C" void p33_free(RustCopy*);
extern "C" uint8_t* p33_allocate(uint8_t domain, size_t bytes);
extern "C" void p33_release(uint8_t domain, uint8_t* block);
// SavedOptionDialog of OptionPopup.h, which frees a copy without a call into Rust.
#include "copy.inc"
extern "C" bool p33_paint(OptionPopup* live, const RustCopy*, int selection, const Facts*);
extern "C" void p33_title(const RustCopy*, bool caption, XpAppText*);
static int blocks, attempts, deny;
extern "C" uint8_t* p33_allocate(uint8_t domain, size_t bytes) {
  assert(domain == 0 && bytes);
  if (++attempts == deny) return nullptr;
  ++blocks;
  // The length stays in front of the block and a mark behind it, so a short block is seen.
  auto* block = static_cast<uint8_t*>(malloc(sizeof(size_t) + bytes + 1));
  memcpy(block, &bytes, sizeof bytes);
  block[sizeof(size_t) + bytes] = 0x5a;
  return block + sizeof(size_t);
}
extern "C" void p33_release(uint8_t domain, uint8_t* block) {
  assert(domain == 0 && block);
  --blocks;
  size_t bytes;
  memcpy(&bytes, block - sizeof(size_t), sizeof bytes);
  assert(block[bytes] == 0x5a);
  free(block - sizeof(size_t));
}
extern "C" void p33_shape(const int16_t* r, int paint, int radius, int width) {
  rust.push_back(fui::line(width ? "stroke" : "fill", {r[0], r[1], r[2], r[3]}, paint, radius, width));
}
extern "C" void p33_text(const int16_t* r, int paint, bool bold, bool centered, int lines, const char* s) {
  if (*s) rust.push_back(fui::label({r[0], r[1], r[2], r[3]}, paint, bold, centered, lines, s));
}
extern "C" int p33_measure(const char* s, int bold) { return fui::measure(s, bold); }

static int differs(const char* what, unsigned at, bool painted) {
  printf("%s, case %u, painted %d\n", what, at, painted);
  for (size_t i = 0; i < std::max(rust.size(), native.size()); ++i) {
    const auto n = i < native.size() ? native[i] : "-", r = i < rust.size() ? rust[i] : "-";
    if (n != r) printf("native %s\nrust   %s\n", n.c_str(), r.c_str());
  }
  return 1;
}

int main() {
  const std::string words = "Remove this very long title from Recent Books and also from every other list on the card";
  const std::string texts[] = {"",
                               "Book",
                               " two  words \n\n last",
                               words,
                               "Unbreakable" + std::string(260, 'w') + " end",
                               "한국어 제목이 여러 줄로 나뉘는 경우를 확인하는 아주 긴 문장 하나이며 마지막 줄에서 "
                               "생략 부호가 붙어야 하는 길이"};
  unsigned cases = 0, scrolled = 0, clipped = 0, pressed = 0;
  for (const auto& title : texts)
    for (const auto& subject : texts)
      for (const auto& body : texts)
        for (int count : {1, 3, 22})
          for (unsigned variant = 0; variant < 6; ++variant) {
            fui::safe = {int16_t(variant * 3), 6, int16_t(variant & 1 ? 311 : 480), int16_t(variant & 2 ? 260 : 790)};
            fui::invertFill = variant != 3;
            fui::radius = variant < 4 ? variant * 4 : 0;
            fui::border = variant == 5 ? 0 : 2;
            const Facts facts{fui::safe, fui::radius, fui::invertFill, fui::border};
            // Two equal widgets. Each language draws and changes its own.
            OptionPopup popup, twin;
            for (auto* p : {&popup, &twin}) {
              p->title = title;
              p->headline = subject;
              p->message = body;
              for (int i = 0; i < count; ++i)
                p->ownedStrings.push_back(i == 4 ? "" : i == 5 ? words : "row" + std::to_string(i));
              p->firstOption = count == 22 ? int(variant) : 0;
              p->pendingScroll = count == 22 && variant == 4 ? 7 : 0;
              p->followSelection = variant != 4;
            }
            const int selection = count == 1 ? 0 : popup.firstOption + 1;
            // The selection of a request can differ from a newer one. The window then stays.
            popup.selectedIndex = twin.selectedIndex = selection + (count > 1 && variant == 5);
            popup.paintFrozen(renderer, selection);
            rust.clear();
            bool painted = p33_paint(&twin, nullptr, selection, &facts);
            if (!painted || rust != native) return differs("live", cases, painted);
            assert(twin.firstOption == popup.firstOption && twin.visibleOptions == popup.visibleOptions);
            assert(!twin.pendingScroll == !popup.pendingScroll && twin.followSelection == popup.followSelection);
            // The new touch areas wait for the publication.
            assert(!twin.uiReady && !twin.interactions.publishedCount());
            assert(twin.interactions.count() == popup.interactions.count());
            for (size_t i = 0; i < popup.interactions.count(); ++i) {
              const auto &a = popup.interactions.data()[i], &b = twin.interactions.data()[i];
              assert(a.rect.x == b.rect.x && a.rect.y == b.rect.y && a.rect.width == b.rect.width &&
                     a.rect.height == b.rect.height && a.action == b.action && a.value == b.value &&
                     a.inputMask == b.inputMask && a.state == b.state && a.focusOrder == b.focusOrder);
            }
            if (count > 1 && !(variant & 1)) {
              // A touch that is down marks its row in the next picture.
              for (auto* p : {&popup, &twin}) {
                p->interactions.publish();
                const auto& r = p->interactions.publishedData()[1].rect;
                fui::InputSnapshot down{};
                down.touchPressed = true;
                down.touchX = r.x + r.width / 2;
                down.touchY = r.y + r.height / 2;
                p->interactions.routePublished(down);
              }
              native.clear();
              popup.paintFrozen(renderer, selection);
              rust.clear();
              painted = p33_paint(&twin, nullptr, selection, &facts);
              if (!painted || rust != native) return differs("pressed", cases, painted);
              pressed += popup.interactions.activeIndex() == 1;
            }
            for (deny = 1; deny <= 2; ++deny) {
              attempts = 0;
              assert(!xp_option_copy(&twin) && attempts == deny && !blocks);
            }
            deny = 0;
            auto* copy = xp_option_copy(&twin);
            assert(copy && blocks == 2);
            for (auto* s : {&twin.title, &twin.headline, &twin.message}) *s = "edited";
            twin.ownedStrings.assign(count, "edited");
            for (bool caption : {false, true}) {
              XpAppText t;
              p33_title(copy, caption, &t);
              assert(std::string(reinterpret_cast<const char*>(t.data), t.len) == (caption ? title : body));
            }
            const auto touched = twin.interactions.count();
            native.clear();
            SavedOptionDialog::capture(popup)->paint(renderer, selection);
            rust.clear();
            painted = p33_paint(nullptr, copy, selection, &facts);
            if (!painted || rust != native) return differs("copy", cases, painted);
            assert(twin.interactions.count() == touched);
            cases % 2 ? p33_free(copy) : delete copy;
            assert(!blocks);
            ++cases;
            scrolled += popup.firstOption > 0;
            for (const auto& s : rust) clipped += s.find("…") != std::string::npos;
            native.clear();
          }
  assert(scrolled > 100 && clipped > 100 && pressed > 100);
  printf("Matched %u live and copied dialogs with the native painter\n", cases);
}
