// The frozen window and Wi-Fi leaves run against a deterministic device.
#include <FreeInkUI.h>
#include <cencode.h>
#include <xp_ui_catalog.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <cassert>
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
  int bodyFontId, smallFontId, titleFontId;
} fonts{1, 2, 3};
auto uiScaleSpec() { return fonts; }
struct {
  bool touch;
  bool hasTouch() const { return touch; }
} mappedInputManager;
struct {
  int getLanguage() const { return 7; }
} I18N;
constexpr int UI_10_FONT_ID = 3, SMALL_FONT_ID = 4, UI_12_FONT_ID = 5;
constexpr int NOTOSANS_12_FONT_ID = 6;
struct Target {
  fui::DeviceContext deviceContext() const {
    fui::DeviceContext device{};
    device.width = renderer.w;
    device.height = renderer.h;
    const auto inset = static_cast<int16_t>(renderer.inset);
    const auto wide = static_cast<int16_t>(2 * inset);
    device.safeArea = {inset, inset, wide, wide};
    return device;
  }
};
Target makeUiTarget(const GfxRenderer&) { return {}; }
#include "band.inc"
#include "catalog.inc"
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

// Arduino 3.3.11 cores/esp32/base64.cpp:38-49, with host storage for the
// successful path. cencode.c writes a terminating NUL after the 44 bytes.
using String = std::string;
namespace base64 {
String encode(const uint8_t* bytes, size_t length) {
  char buffer[base64_encode_expected_len(32) + 1]{};
  base64_encodestate state;
  base64_init_encodestate(&state);
  int n = base64_encode_block(reinterpret_cast<const char*>(bytes), length, buffer, &state);
  n += base64_encode_blockend(buffer + n, &state);
  assert(n == 44 && buffer[n] == 0 && buffer[n - 1] == '=');
  return String(buffer);
}
}  // namespace base64
auto encode =
#include "post_guard.inc"
    ;

void keys() {
  for (int seed = 0; seed < 259; ++seed) {
    uint8_t bytes[32]{}, text[44]{};
    if (seed < 256) {
      for (int i = 0; i < 32; ++i) bytes[i] = seed + i;
    } else if (seed == 257) {
      std::fill_n(bytes, 32, 0xff);
    } else if (seed == 258) {
      bytes[0] = 0xfb;
      bytes[1] = 0xff;
    }
    const auto n = encode(bytes, sizeof(bytes), text, sizeof(text));
    assert(n == 44);
    std::cout.write(reinterpret_cast<const char*>(text), n) << '\n';
  }
}

void listFields(const XpUiListStyle& row) {
  for (int v : {int(row.row_height), int(row.row_gap), int(row.inset), int(row.padding), int(row.scroll_width),
                int(row.radius), int(row.selection), int(row.scroll_left), int(row.bold)}) {
    std::cout << v << ' ';
  }
}

void layouts() {
  for (bool touch : {false, true}) {
    mappedInputManager.touch = touch;
    XpUiWifiLayout wifi{};
    WifiPhysical::screenFacts(nullptr, &wifi);
    const auto& b = wifi.base;
    std::cout << "wifi " << GUI.kind << ' ' << renderer.w << ' ' << renderer.h << ' ' << int(b.touch) << ' ';
    listFields(b.list);
    for (int v : {int(b.top_padding), int(b.header_height), int(b.tab_height), int(b.spacing), int(b.side_padding),
                  int(wifi.popup_border), int(wifi.popup_radius)})
      std::cout << v << ' ';
    std::cout << '\n';
    for (auto screen : {XP_UI_CATALOG_SERVERS, XP_UI_CATALOG_EDITOR, XP_UI_CATALOG_BROWSER, XP_UI_CATALOG_PLUGINS,
                        XP_UI_CATALOG_HUB}) {
      XpUiCatalogLayout l{};
      const auto kind = fillLayout(&l, screen, 0);
      std::cout << "catalog " << int(kind) << ' ' << l.list.screen.w << ' ' << l.list.screen.h << ' ' << int(l.touch)
                << ' ' << int(screen) << ' ';
      listFields(l.list);
      const auto& m = GUI.getMetrics();
      for (int v : {m.topPadding, m.headerHeight, m.tabBarHeight, m.verticalSpacing, int(l.side_padding),
                    int(l.popup_border), int(l.popup_radius), int(l.popup_padding), int(l.popup_gap),
                    int(l.popup_side_margin), int(l.selection_padding), int(l.hints_height)})
        std::cout << v << ' ';
      std::cout << '\n';
    }
  }
}

int main() {
  keys();
  clocks();
  for (int k : {0, 1, 2, 3}) {
    GUI.kind = k;
    for (int panel : {0, 1}) {
      for (int o : {0, 1, 2, 3}) {
        renderer = {panel ? 480 : 528, panel ? 800 : 792, 3 * o};
        if (o & 1) std::swap(renderer.w, renderer.h);
        layouts();
        for (int offset : {-4, 0, 9}) {
          BoardConfig::ACTIVE.headerOffsetY = offset;
          for (int minimum : {44, 48, 54, 67}) {
            for (int drop : {-7, 0, 6}) {
              const auto hit = searchButtonRect(drop, minimum);
              std::cout << "hit ";
              for (int v : {k, renderer.w, renderer.h, renderer.inset, offset, minimum, drop, int(hit.x), int(hit.y),
                            int(hit.w), int(hit.h)})
                std::cout << v << ' ';
              std::cout << '\n';
            }
          }
        }
      }
    }
  }
}
