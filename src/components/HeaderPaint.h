#pragma once

#include <FreeInkUI.h>

#include <algorithm>

// The passive screen header, call for call the drawing of the SDK's header().
// That one keeps three button records and full style tables on the stack while
// a title is drawn, and a title can open a card font file. Here each style and
// button lives only in a leaf that returns before the next text.
//
// It reads the HeaderProps fields that BaseTheme and PreparedHeader set: title,
// rightLabel, icon-only leading and trailing buttons, a battery icon on the
// right and a clock on the left. Both style sets must be explicit. No hit rects.
namespace header_paint {

[[gnu::noinline]] inline void paintPanel(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                         const freeink::ui::HeaderProps& props) {
  namespace fui = freeink::ui;
  const fui::BoxStyle& style = props.styles.normal;
  const fui::Insets& bleed = props.bleed;
  const fui::Rect chrome{static_cast<int16_t>(rect.x - bleed.left), static_cast<int16_t>(rect.y - bleed.top),
                         static_cast<int16_t>(rect.width + bleed.left + bleed.right),
                         static_cast<int16_t>(rect.height + bleed.top + bleed.bottom)};
  target.fill(chrome, style.background, style.radius, style.corners);
  fui::drawBorderEdges(target, chrome, style.border, style.borderWidth, style.radius, style.corners, props.borderEdges);
}

[[gnu::noinline]] inline void paintIcon(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                        const freeink::ui::BitmapRef& icon, const freeink::ui::StyleSet& styles,
                                        uint8_t radius) {
  namespace fui = freeink::ui;
  const fui::BoxStyle& style = styles.normal;
  if (!radius) radius = style.radius;
  target.fill(rect, style.background, radius, style.corners);
  fui::drawBorderEdges(target, rect, style.border, style.borderWidth, radius, style.corners, fui::EdgesAll);
  const fui::Rect content = rect.inset(fui::Insets{2, 4, 2, 4});
  if (content.empty()) return;
  target.bitmap(
      fui::centeredRect(content, fui::Size{static_cast<int16_t>(icon.width), static_cast<int16_t>(icon.height)}), icon,
      fui::BitmapMode::Center, style.foreground);
}

// The outline of the battery icon, without its terminal nub.
inline freeink::ui::Rect batteryBody(freeink::ui::Rect rect, const freeink::ui::BatteryIndicatorProps& battery) {
  const int16_t height = std::max<int16_t>(6, battery.glyphHeight);
  const int16_t width = std::max<int16_t>(8, battery.glyphWidth);
  return {static_cast<int16_t>(rect.right() - width - 2), static_cast<int16_t>(rect.y + (rect.height - height) / 2),
          width, height};
}

[[gnu::noinline]] inline void paintBattery(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                           const freeink::ui::BatteryIndicatorProps& battery) {
  namespace fui = freeink::ui;
  const fui::Rect body = batteryBody(rect, battery);
  const fui::Rect cavity = body.inset(fui::Insets{2, 2, 2, 2});
  const fui::Paint ink = fui::Paint::solid(battery.color);
  target.stroke(body, ink, 1);
  const int16_t nub = static_cast<int16_t>(body.height / 2);
  target.fill({body.right(), static_cast<int16_t>(body.y + (body.height - nub) / 2), 2, nub}, ink);
  int fill = cavity.width * std::min<int>(100, battery.percent) / 100;
  // The bolt draws in the inverse color. Keep enough fill below it at low charge.
  if (battery.charging)
    fill = std::max(
        fill, std::min(cavity.width / 2 + std::max(2, (cavity.height - 2) / 2) + 1, static_cast<int>(cavity.width)));
  if (fill > 0) target.fill({cavity.x, cavity.y, static_cast<int16_t>(fill), cavity.height}, ink);
  if (!battery.charging) return;
  static constexpr uint8_t BOLT_5X8[] = {0x18, 0x30, 0x60, 0xF8, 0x30, 0x60, 0xC0, 0x80};
  fui::BitmapRef bolt;
  bolt.data = BOLT_5X8;
  bolt.width = 5;
  bolt.height = 8;
  bolt.format = fui::BitmapFormat::BW1;
  target.bitmap(fui::centeredRect(cavity, fui::Size{5, 8}), bolt, fui::BitmapMode::Center,
                fui::Paint::solid(fui::invertedColor(battery.color)));
}

// Centers the visible ink of a status text between Y and Y + HEIGHT.
[[gnu::noinline]] inline freeink::ui::Rect statusRect(const freeink::ui::DrawTarget& target, int16_t x, int16_t y,
                                                      int16_t width, int16_t height, const char* text,
                                                      // cppcheck-suppress passedByValue // As the SDK's text calls.
                                                      freeink::ui::TextStyle style) {
  const int16_t line = target.lineHeight(style.font);
  const freeink::ui::Rect ink = target.inkBounds(style.font, text, style);
  return {x, static_cast<int16_t>(y + (height - ink.height) / 2 - ink.y), width, line};
}

// The title rect after the reserves for the battery, the clock and both icons.
struct Layout {
  freeink::ui::Rect content;
  int16_t batteryWidth = 0;
  int16_t clockWidth = 0;
};

[[gnu::noinline]] inline Layout paintChrome(freeink::ui::DrawTarget& target, freeink::ui::Rect rect,
                                            const freeink::ui::HeaderProps& props) {
  namespace fui = freeink::ui;
  paintPanel(target, rect, props);
  const int16_t side = props.sidePadding < 0 ? 6 : props.sidePadding;
  Layout layout{rect.inset(fui::Insets{0, side, 0, side})};
  fui::Rect& content = layout.content;
  const bool centered = props.titleText.align == fui::TextAlign::Center;
  const auto& status = props.status;
  const auto& battery = status.battery;
  if (status.showBattery) {
    layout.batteryWidth = static_cast<int16_t>(battery.glyphWidth + 2);
    if (battery.label) {
      layout.batteryWidth = static_cast<int16_t>(
          layout.batteryWidth + battery.gap + target.measureText(battery.text.font, battery.label, battery.text).width);
    }
  }
  if (status.clockText) layout.clockWidth = target.measureText(battery.text.font, status.clockText, battery.text).width;
  // The title only gives up width while its ink shares the status strip.
  const int16_t line = target.lineHeight(props.titleText.font);
  if (status.showBattery && static_cast<int16_t>((rect.height - line) / 2 + props.titleOffsetY) < status.stripHeight) {
    content.width = static_cast<int16_t>(content.width - layout.batteryWidth - 8);
  }
  const auto top = static_cast<int16_t>(rect.y + 4 + props.actionOffsetY);
  if (props.leadingIcon && props.leadingAction != fui::NO_ACTION) {
    const int16_t size = props.leadingSize > 0 ? props.leadingSize : static_cast<int16_t>(rect.height - 8);
    paintIcon(target, {static_cast<int16_t>(rect.x + 4), top, size, size}, props.leadingIcon, props.leadingStyles,
              props.leadingRadius);
    // A left title starts just right of the ink of the icon.
    const auto inset = static_cast<int16_t>(4 + (size + props.leadingIcon.width) / 2 + 6 - side);
    if (!centered && inset > 0) {
      content.x = static_cast<int16_t>(content.x + inset);
      content.width = static_cast<int16_t>(content.width - inset);
    }
  }
  if (props.trailingIcon && props.trailingAction != fui::NO_ACTION) {
    const int16_t size = props.trailingSize > 0 ? props.trailingSize : static_cast<int16_t>(rect.height - 8);
    paintIcon(target, {static_cast<int16_t>(rect.right() - 12 - size), top, size, size}, props.trailingIcon,
              props.trailingStyles, props.trailingRadius);
    if (!centered) content.width = static_cast<int16_t>(content.width - size - 8);
  }
  return layout;
}

// Places the right label on the title's line and takes its width from the title.
[[gnu::noinline]] inline freeink::ui::Rect rightLabelRect(const freeink::ui::DrawTarget& target,
                                                          freeink::ui::Rect& title,
                                                          const freeink::ui::HeaderProps& props) {
  namespace fui = freeink::ui;
  const fui::Size size = target.measureText(props.subtitleText.font, props.rightLabel, props.subtitleText);
  const int16_t line = target.lineHeight(props.titleText.font);
  const auto top = static_cast<int16_t>(title.y + (title.height - line) / 2);
  const fui::Rect label{static_cast<int16_t>(title.right() - size.width),
                        static_cast<int16_t>(top + line - size.height), size.width, size.height};
  const auto used = static_cast<int16_t>(size.width + 6);
  title.width = static_cast<int16_t>(title.width - used);
  if (props.titleText.align == fui::TextAlign::Center) {
    // A centered title gives up the same width on both sides.
    title.x = static_cast<int16_t>(title.x + used);
    title.width = static_cast<int16_t>(title.width - used);
  }
  return label;
}

[[gnu::noinline]] inline void paint(freeink::ui::DrawTarget& target, const freeink::ui::Rect rect,
                                    const freeink::ui::HeaderProps& props) {
  namespace fui = freeink::ui;
  Layout layout = paintChrome(target, rect, props);
  if (props.title) {
    fui::Rect& title = layout.content;
    title.y = static_cast<int16_t>(title.y + props.titleOffsetY);
    if (props.rightLabel) target.text(rightLabelRect(target, title, props), props.rightLabel, props.subtitleText);
    target.text(title, props.title, props.titleText);
  }
  const auto& status = props.status;
  const auto& battery = status.battery;
  const int16_t inset = status.edgeInset < 0 ? (props.sidePadding < 0 ? 6 : props.sidePadding) : status.edgeInset;
  if (status.showBattery) {
    const fui::Rect slot{static_cast<int16_t>(rect.right() - inset - layout.batteryWidth), rect.y, layout.batteryWidth,
                         status.stripHeight};
    paintBattery(target, slot, battery);
    if (battery.label) {
      const fui::Rect body = batteryBody(slot, battery);
      fui::TextStyle style = battery.text;
      style.align = fui::TextAlign::Right;
      const auto width = static_cast<int16_t>(body.x - battery.gap - slot.x);
      fui::drawText(target, statusRect(target, slot.x, body.y, width, body.height, battery.label, style), battery.label,
                    style);
    }
  }
  if (layout.clockWidth > 0) {
    target.text(statusRect(target, static_cast<int16_t>(rect.x + inset), rect.y, layout.clockWidth, status.stripHeight,
                           status.clockText, battery.text),
                status.clockText, battery.text);
  }
}

}  // namespace header_paint
