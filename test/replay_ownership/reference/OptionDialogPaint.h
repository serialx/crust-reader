#pragma once

#include <FreeInkUI.h>

// The native option dialog on its last revision, 9edf4bd46. Rust draws it now (option_popup/saved.rs).
// The vertical option dialog of OptionPopup, call for call the drawing of the
// SDK's optionDialog() and button(). Those keep four full style tables on the
// stack while a label is drawn, and a label can open a card font file. Here
// the style table lives only in the leaf that fills a button.
namespace option_dialog {

struct Dialog {
  const char* title = nullptr;
  const char* headline = nullptr;
  const char* message = nullptr;
  freeink::ui::FontId font = 0;
  freeink::ui::Insets padding{};
  int16_t gap = 0;
  int16_t buttonHeight = 0;
  uint8_t borderWidth = 0;
  uint8_t radius = 0;
  // Rounded invert-fill themes use a black pill, not the default gray focus cursor.
  bool pill = false;
  uint8_t pillRadius = 0;
};

inline freeink::ui::TextStyle textStyle(const Dialog& dialog, uint8_t maxLines, bool bold = false) {
  freeink::ui::TextStyle style;
  style.font = dialog.font;
  style.align = freeink::ui::TextAlign::Center;
  style.maxLines = maxLines;
  style.bold = bold;
  return style;
}

// Captions like "Remove from Recent Books?" overflow the narrow portrait
// dialog in one line; let them wrap and the panel grow.
inline freeink::ui::TextStyle titleStyle(const Dialog& dialog) { return textStyle(dialog, 2, true); }
inline freeink::ui::TextStyle headlineStyle(const Dialog& dialog) { return textStyle(dialog, 3); }
inline freeink::ui::TextStyle messageStyle(const Dialog& dialog) { return textStyle(dialog, 6); }

// optionDialogHeight() for SHOWN vertical options.
[[gnu::noinline]] inline int16_t height(const freeink::ui::DrawTarget& target, const Dialog& dialog, int16_t width,
                                        int shown) {
  namespace fui = freeink::ui;
  const auto textWidth = static_cast<int16_t>(width - dialog.padding.left - dialog.padding.right);
  int total = dialog.padding.top + dialog.padding.bottom;
  const auto add = [&](const char* text, fui::TextStyle style, int gap) {
    if (text) total += fui::measureWrappedText(target, text, style, textWidth).height + gap;
  };
  add(dialog.title, titleStyle(dialog), dialog.gap);
  add(dialog.headline, headlineStyle(dialog), dialog.gap);
  add(dialog.message, messageStyle(dialog), 0);
  return static_cast<int16_t>(total + shown * (dialog.buttonHeight + dialog.gap));
}

[[gnu::noinline]] inline void paintPanel(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                         const Dialog& dialog) {
  namespace fui = freeink::ui;
  target.fill(rect, fui::Paint::solid(fui::Color::White), dialog.radius, fui::CornersAll);
  if (dialog.borderWidth > 0) {
    target.stroke(rect, fui::Paint::solid(fui::Color::Black), dialog.borderWidth, dialog.radius, fui::CornersAll);
  }
}

// Draws wrapped lines from the top of the rect and returns their number.
[[gnu::noinline]] inline int16_t paintLines(freeink::ui::DrawTarget& target, freeink::ui::Rect rect, const char* text,
                                            freeink::ui::TextStyle style) {
  freeink::ui::TextStyle lineStyle = style;
  lineStyle.align = freeink::ui::TextAlign::Left;  // runs arrive already positioned
  lineStyle.maxLines = 1;
  int16_t lines = 0;
  freeink::ui::layoutText(target, rect, text, style, [&](const char* line, freeink::ui::Rect r) {
    target.text(r, line, lineStyle);
    ++lines;
  });
  return lines;
}

// Fills one button and returns the style of its label.
[[gnu::noinline]] inline freeink::ui::TextStyle paintButton(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                                            const Dialog& dialog, freeink::ui::State state) {
  namespace fui = freeink::ui;
  fui::StyleSet styles = fui::defaultButtonStyles();
  if (dialog.pill) {
    styles.focused = styles.selected;
    fui::setStyleRadius(styles, dialog.pillRadius);
  }
  const fui::BoxStyle& box = styles.resolve(state);
  target.fill(rect, box.background, box.radius, box.corners);
  return fui::textStyleWithForeground(textStyle(dialog, 1), box.foreground);
}

// LABEL(i) names option FIRST + i. Each shown option registers its hit rect
// before it is drawn.
template <size_t capacity, class Label>
inline void paint(freeink::ui::Frame<capacity>& frame, const freeink::ui::Rect rect, const Dialog& dialog, int first,
                  int shown, int selected, freeink::ui::ActionId action, const Label& label) {
  namespace fui = freeink::ui;
  paintPanel(frame.target(), rect, dialog);
  const fui::Rect content = rect.inset(dialog.padding);
  int16_t y = content.y;
  // A rect of height 1 anchors the block at its top.
  const auto lines = [&](const char* text, fui::TextStyle style) {
    if (!text) return;
    const int16_t lineHeight = frame.target().lineHeight(style.font);
    const int16_t count = paintLines(frame.target(), {content.x, y, content.width, 1}, text, style);
    y = static_cast<int16_t>(y + count * lineHeight + dialog.gap);
  };
  lines(dialog.title, titleStyle(dialog));
  lines(dialog.headline, headlineStyle(dialog));
  const int pitch = dialog.buttonHeight + dialog.gap;
  const auto top = static_cast<int16_t>(content.bottom() - (shown * pitch - dialog.gap));
  if (dialog.message) {
    fui::drawText(frame.target(), {content.x, y, content.width, static_cast<int16_t>(top - dialog.gap - y)},
                  dialog.message, messageStyle(dialog));
  }
  for (int row = 0; row < shown; ++row) {
    const fui::Rect button{content.x, static_cast<int16_t>(top + row * pitch), content.width, dialog.buttonHeight};
    const auto value = static_cast<int16_t>(first + row);
    const fui::State base = first + row == selected ? fui::StateFocused : fui::StateNormal;
    frame.hit(fui::ensureMinTouchRect(button, frame.device().minTouchSize, frame.screen()), action, value,
              fui::InputTouch, base);
    const fui::TextStyle style = paintButton(frame.target(), button, dialog, frame.stateFor(action, value, base));
    const fui::Rect inner = button.inset(fui::Insets{2, 4, 2, 4});
    const char* text = label(first + row);
    if (!inner.empty() && text) frame.target().text(inner, text, style);
  }
}

}  // namespace option_dialog
