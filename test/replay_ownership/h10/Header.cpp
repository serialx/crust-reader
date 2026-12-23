// Compare header_paint with the SDK's header(): each draw and measurement in
// order, over every property that the firmware sets.
#include <FreeInkUI.h>

#include "HeaderPaint.h"
#include "UiTrace.h"

static std::string run(const fui::HeaderProps& props, fui::Rect rect, bool sdk) {
  Trace target;
  if (sdk) {
    const fui::DeviceContext device{528, 792};
    const fui::InputSnapshot input{};
    fui::InteractionBuffer<1> hits;
    fui::Frame<1> frame(target, device, input, hits);
    fui::header(frame, rect, props);
  } else {
    header_paint::paint(target, rect, props);
  }
  return target.log;
}

int main() {
  static constexpr uint8_t pixels[32 * 4] = {0x12, 0x34};
  fui::BitmapRef icon;
  icon.data = pixels;
  icon.width = icon.height = 32;
  icon.format = fui::BitmapFormat::Mask1;
  const char* const titles[] = {nullptr, "", "Settings", "A title that is much longer than the band of the header"};
  const char* const labels[] = {nullptr, "12/345"};
  const char* const percents[] = {nullptr, "7%", "100%"};
  const char* const clocks[] = {nullptr, "", "12:34 PM"};
  int cases = 0;
  for (int text = 0; text < 72; ++text)
    for (int look = 0; look < 128; ++look)
      for (int percent : {0, 7, 55, 100, 200}) {
        fui::HeaderProps p;
        p.title = titles[text % 4];
        p.rightLabel = labels[text / 4 % 2];
        p.status.battery.label = percents[text / 8 % 3];
        p.status.clockText = clocks[text / 24];
        p.titleText.font = 2;
        p.titleText.bold = look & 1;
        p.titleText.align = look & 2 ? fui::TextAlign::Center : fui::TextAlign::Left;
        p.status.battery.text.font = 3;
        p.status.showBattery = look & 4 || percent == 55;
        p.status.battery.percent = static_cast<uint8_t>(percent);
        p.status.battery.charging = look & 8;
        p.status.battery.glyphWidth = look & 1 ? 16 : 5;
        p.status.battery.glyphHeight = look & 1 ? 12 : 4;
        p.status.stripHeight = look & 16 ? 20 : 0;
        p.status.edgeInset = look & 1 ? 14 : -1;
        p.sidePadding = look & 2 ? 20 : -1;
        p.borderEdges = look & 4 ? fui::EdgeBottom : fui::EdgesAll;
        p.styles = fui::defaultPopupStyles();
        p.styles.normal.border = look & 8 ? fui::Paint::solid(fui::Color::Black) : fui::Paint::none();
        p.styles.normal.borderWidth = look & 16 ? 3 : 0;
        p.styles.normal.radius = look & 1 ? 6 : 0;
        p.bleed = look & 2 ? fui::Insets{0, 9, 0, 11} : fui::Insets{};
        p.titleOffsetY = look & 4 ? 13 : 0;
        p.actionOffsetY = look & 8 ? 9 : 0;
        p.leadingStyles = p.trailingStyles = fui::plainStyles(fui::Paint::solid(fui::Color::Black));
        if (look & 1) p.trailingStyles = fui::defaultButtonStyles();
        p.leadingSize = p.trailingSize = look & 16 ? 48 : 0;
        p.trailingRadius = look & 2 ? 5 : 0;
        if (look & 32) {
          p.leadingIcon = icon;
          p.leadingAction = 1;
        }
        if (look & 64) {
          p.trailingIcon = icon;
          p.trailingAction = 1;
        }
        // A tall list band and a short Home band.
        for (const fui::Rect rect : {fui::Rect{3, 5, 480, 84}, fui::Rect{0, 0, 200, 40}}) {
          const auto expected = run(p, rect, true), actual = run(p, rect, false);
          if (expected != actual) {
            printf("header %d %d %d differs\n--- SDK\n%s--- header_paint\n%s", text, look, percent, expected.c_str(),
                   actual.c_str());
            return 1;
          }
          ++cases;
        }
      }
  printf("Matched %d headers with the SDK\n", cases);
}
