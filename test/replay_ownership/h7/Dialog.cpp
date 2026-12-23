// Compare option_dialog with the SDK's optionDialog(): each draw, measurement
// and hit rect in order, over many dialog shapes.
#include <FreeInkUI.h>

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <string>

#include "OptionDialogPaint.h"

namespace fui = freeink::ui;

struct Trace : fui::DrawTarget {
  mutable std::string log;
  template <class... Args>
  void add(const char* format, Args... args) const {
    char line[512];
    snprintf(line, sizeof(line), format, args...);
    log += line;
  }
  void style(fui::TextStyle s) const {
    add(" %d %d %d %d %d %d %d\n", s.font, int(s.align), int(s.color), s.maxLines, s.bold, s.inverted, int(s.rotation));
  }
  fui::Size measureText(fui::FontId font, const char* s, fui::TextStyle t) const override {
    add("measure %d %s", font, s);
    style(t);
    return {static_cast<int16_t>((t.bold ? 7 : 6) * strlen(s)), 16};
  }
  int16_t lineHeight(fui::FontId) const override { return 16; }
  void paint(const char* op, fui::Rect r, fui::Paint p, int width, int radius, int corners) {
    add("%s %d %d %d %d %d %d %d %d %d\n", op, r.x, r.y, r.width, r.height, int(p.kind), int(p.color), width, radius,
        corners);
  }
  void fill(fui::Rect r, fui::Paint p, uint8_t radius, uint8_t corners) override {
    paint("fill", r, p, 0, radius, corners);
  }
  void stroke(fui::Rect r, fui::Paint p, uint8_t width, uint8_t radius, uint8_t corners) override {
    paint("stroke", r, p, width, radius, corners);
  }
  void text(fui::Rect r, const char* s, fui::TextStyle t) override {
    add("text %d %d %d %d %s", r.x, r.y, r.width, r.height, s);
    style(t);
  }
  void line(fui::Point, fui::Point, uint8_t, fui::Paint) override { abort(); }
  void triangle(fui::Point, fui::Point, fui::Point, fui::Paint) override { abort(); }
  void bitmap(fui::Rect, fui::BitmapRef, fui::BitmapMode, fui::Paint, fui::Rotation) override { abort(); }
};

static const char* const labels[] = {"One", "", "A label that is much wider than the button can be", "4", "Five"};

// The dialog that OptionPopup built before option_dialog existed.
static fui::OptionDialogProps sdk(const option_dialog::Dialog& d) {
  fui::OptionDialogProps p;
  p.title = d.title;
  p.headline = d.headline;
  p.message = d.message;
  p.messageText.font = p.titleText.font = p.headlineText.font = p.buttonText.font = d.font;
  p.messageText.align = p.titleText.align = p.headlineText.align = fui::TextAlign::Center;
  p.titleText.bold = true;
  p.titleText.maxLines = 2;
  p.headlineText.maxLines = 3;
  p.messageText.maxLines = 6;
  p.verticalOptions = true;
  p.inputMask = fui::InputTouch;
  p.padding = d.padding;
  p.gap = d.gap;
  p.buttonHeight = d.buttonHeight;
  if (d.pill) {
    p.buttonStyles = fui::defaultButtonStyles();
    p.buttonStyles.focused = p.buttonStyles.selected;
    fui::setStyleRadius(p.buttonStyles, d.pillRadius);
  }
  p.styles = fui::defaultPopupStyles();
  p.styles.normal.border = fui::Paint::solid(fui::Color::Black);
  p.styles.normal.borderWidth = d.borderWidth;
  p.styles.normal.radius = d.radius;
  return p;
}

static std::string run(const option_dialog::Dialog& d, int width, int shown, int first, int selected, bool native) {
  Trace target;
  const fui::DeviceContext device{400, 640};
  const fui::InputSnapshot input{};
  fui::InteractionBuffer<17> hits;
  hits.beginPublishCycle();
  fui::Frame<17> frame(target, device, input, hits);
  auto props = sdk(d);
  const auto w = static_cast<int16_t>(width);
  const int empty = native ? fui::optionDialogHeight(target, props, w) : option_dialog::height(target, d, w, 0);
  fui::DialogOption options[16];
  for (int i = 0; i < shown; ++i) {
    options[i].label = labels[(first + i) % 5];
    options[i].action = 1;
    options[i].value = static_cast<int16_t>(first + i);
    options[i].state = first + i == selected ? fui::StateFocused : fui::StateNormal;
  }
  props.options = options;
  props.optionCount = static_cast<uint8_t>(shown);
  const auto h = native ? fui::optionDialogHeight(target, props, w) : option_dialog::height(target, d, w, shown);
  target.add("heights %d %d\n", empty, h);
  const fui::Rect rect{7, 11, w, h};
  if (native)
    fui::optionDialog(frame, rect, props);
  else
    option_dialog::paint(frame, rect, d, first, shown, selected, 1, [](int i) { return labels[i % 5]; });
  hits.publish();
  for (int i = 0; i < 17; ++i) {
    const auto& hit = hits.publishedData()[i];
    target.add("hit %d %d %d %d %d %d %d %d\n", hit.rect.x, hit.rect.y, hit.rect.width, hit.rect.height, hit.action,
               hit.value, hit.inputMask, hit.state);
  }
  return target.log;
}

int main() {
  const char* const texts[] = {nullptr, "Title", "Remove from Recent Books? This caption needs more than one line",
                               "two\nlines and an unbreakablewordthatdoesnotfitinanyofthelinesofthisnarrowdialogpanel"};
  int cases = 0;
  for (int text = 0; text < 64; ++text)
    for (int width : {6, 60, 225, 390})
      for (int shown : {1, 3, 16})
        for (int look = 0; look < 8; ++look) {
          option_dialog::Dialog d;
          d.title = texts[text % 4];
          d.headline = texts[text / 4 % 4];
          d.message = texts[text / 16];
          d.font = 1;
          d.padding = look & 1 ? fui::Insets{12, 12, 12, 12} : fui::Insets{0, 0, 0, 0};
          d.gap = look & 2 ? 5 : 0;
          d.buttonHeight = look & 4 ? 28 : 3;
          d.borderWidth = look & 1 ? 2 : 0;
          d.radius = look & 2 ? 10 : 0;
          d.pill = look & 4;
          d.pillRadius = d.pill ? 8 : 0;
          const int first = look, selected = look & 1 ? first + shown - 1 : first + shown;
          const auto expected = run(d, width, shown, first, selected, true);
          const auto actual = run(d, width, shown, first, selected, false);
          if (expected != actual) {
            printf("dialog %d %d %d %d differs\n--- SDK\n%s--- option_dialog\n%s", text, width, shown, look,
                   expected.c_str(), actual.c_str());
            return 1;
          }
          ++cases;
        }
  printf("Matched %d option dialogs with the SDK\n", cases);
}
