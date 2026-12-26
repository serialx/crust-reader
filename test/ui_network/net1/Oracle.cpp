// The frozen window and Wi-Fi leaves run against a deterministic device.
#include <FreeInkUI.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <cstring>
#include <iostream>
#include <string>

#include "metrics.inc"

namespace fui = freeink::ui;
struct GfxRenderer {
  int w, h, inset;
  int getScreenWidth() const { return w; }
  int getScreenHeight() const { return h; }
  void getOrientedViewableTRBL(int* top, int* right, int* bottom, int* left) const {
    *top = *right = inset;
    *bottom = *left = 2 * inset;
  }
} renderer;
namespace BoardConfig {
struct {
  int headerOffsetY, cornerRadius;
} ACTIVE;
}  // namespace BoardConfig
struct UITheme {
  static UITheme getInstance() { return {}; }
  static inline int kind;
  const Metrics& getMetrics() const { return metrics[kind]; }
  int homeThemeKind() const { return kind; }
  fui::Rect getScreenSafeArea(const GfxRenderer&, bool, bool) const { return {2, 3, 400, 600}; }
} GUI;
struct BaseTheme {
  static constexpr int HEADER_STATUS_TOP = 10;
  static fui::Rect headerBand(const GfxRenderer&, fui::Rect, fui::HeaderProps&);
};
int headerBandTopShift() { return BaseTheme::HEADER_STATUS_TOP - GUI.getMetrics().topPadding; }
struct Token {
  int16_t minTouchSize;
};
Token refreshSharedUiThemeTokens(int16_t line) { return {line}; }
struct WifiPhysical {
  static void screenFacts(void*, XpUiWifiLayout*);
};
struct {
  int bodyFontId, smallFontId;
} fonts{1, 2};
auto uiScaleSpec() { return fonts; }
struct {
  bool hasTouch() const { return true; }
} mappedInputManager;
struct {
  int getLanguage() const { return 7; }
} I18N;
constexpr int UI_10_FONT_ID = 3, SMALL_FONT_ID = 4, UI_12_FONT_ID = 5;
#include "band.inc"
#include "search.inc"
#include "wifi.inc"

struct {
  uint8_t clockHasBeenSynced;
} SETTINGS;
struct {
  uint8_t (*read)();
  void (*mark)();
} legacy{
#include "clock.inc"
};

// d490e7a90 settings/actions.rs and wifi_owner/effects.rs. An attempt,
// the byte at each save and trusted-time start have distinct markers.
void clocks() {
  for (int bits = 0; bits < 16; ++bits) {
    SETTINGS.clockHasBeenSynced = bits & 1;
    const bool manual = bits & 2, available = bits & 4, success = bits & 8;
    std::cout << "clock ";
    if (available && (manual || !legacy.read())) {
      std::cout << 'A';
      if (success) {
        legacy.mark();
        std::cout << 'S' << int(SETTINGS.clockHasBeenSynced);
      }
    }
    if (!manual) std::cout << 'T';
    std::cout << int(SETTINGS.clockHasBeenSynced) << '\n';
  }
}

// Feed the fixed SDK boundary with independently encoded public vectors.
using String = std::string;
namespace base64 {
String encode(const uint8_t*, size_t) {
  String text;
  std::getline(std::cin, text);
  return text;
}
}  // namespace base64
auto encode =
#include "post_guard.inc"
    ;

int main() {
  for (int seed = 0; seed < 256; ++seed) {
    uint8_t bytes[32]{}, text[44]{};
    for (int i = 0; i < 32; ++i) bytes[i] = seed + i;
    const auto n = encode(bytes, sizeof(bytes), text, sizeof(text));
    std::cout.write(reinterpret_cast<const char*>(text), n) << '\n';
  }
  clocks();
  for (int k : {0, 1, 2, 3}) {
    GUI.kind = k;
    for (int panel : {0, 1}) {
      for (int o : {0, 1, 2, 3}) {
        renderer = {panel ? 480 : 528, panel ? 800 : 792, 3 * o};
        if (o & 1) std::swap(renderer.w, renderer.h);
        XpUiWifiLayout l{};
        WifiPhysical::screenFacts(nullptr, &l);
        const auto& b = l.base;
        const auto& row = b.list;
        for (int offset : {-4, 0, 9}) {
          BoardConfig::ACTIVE.headerOffsetY = offset;
          for (int minimum : {44, 48, 54, 67}) {
            for (int drop : {-7, 0, 6}) {
              const auto hit = searchButtonRect(drop, minimum);
              for (int v : {k,
                            renderer.w,
                            renderer.h,
                            renderer.inset,
                            offset,
                            minimum,
                            drop,
                            int(hit.x),
                            int(hit.y),
                            int(hit.w),
                            int(hit.h),
                            int(row.row_height),
                            int(row.row_gap),
                            int(row.inset),
                            int(row.padding),
                            int(row.scroll_width),
                            int(row.radius),
                            int(row.selection),
                            int(row.scroll_left),
                            int(row.bold),
                            int(b.top_padding),
                            int(b.header_height),
                            int(b.tab_height),
                            int(b.spacing),
                            int(b.side_padding),
                            int(l.popup_border),
                            int(l.popup_radius)}) {
                std::cout << v << ' ';
              }
              std::cout << '\n';
            }
          }
        }
      }
    }
  }
}
