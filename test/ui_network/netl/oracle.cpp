// A deterministic renderer around the two NETL boundaries. Each case calls
// both owners with the same installed theme, current language and insets.
#include <FreeInkUI.h>
#include <xp_ui_catalog.h>
#include <xp_ui_network.h>

#include <algorithm>
#include <cstdint>
#include <cstdlib>

#include "components/UIScale.h"
#include "metrics.inc"

namespace fui = freeink::ui;
struct GfxRenderer {
  int w, h, turn, bezel;
  int getScreenWidth() const { return w; }
  int getScreenHeight() const { return h; }
  void getOrientedViewableTRBL(int* t, int* r, int* b, int* l) const {
    int i = turn;
    for (auto* v : {t, r, b, l}) *v = bezel * (1 + i++ % 4);
  }
} renderer;
namespace BoardConfig {
struct {
  int headerOffsetY, cornerRadius;
} ACTIVE;
}  // namespace BoardConfig
struct UITheme {
  static UITheme& getInstance();
  Metrics m;
  int kind;
  const Metrics& getMetrics() const { return m; }
  uint8_t homeThemeKind() const { return kind; }
  static fui::Rect getContentArea(const GfxRenderer& g) {
    int t, r, b, l;
    g.getOrientedViewableTRBL(&t, &r, &b, &l);
    return {int16_t(l), int16_t(t), int16_t(g.w - l - r), int16_t(g.h - t - b)};
  }
  fui::Rect getScreenSafeArea(const GfxRenderer& g, bool header, bool footer) const {
    if (!header || footer) std::abort();
    return {11, 29, int16_t(g.w - 35), int16_t(g.h - 73)};
  }
} GUI;
UITheme& UITheme::getInstance() { return GUI; }
struct {
  bool touch;
  bool hasTouch() const { return touch; }
} mappedInputManager;
struct {
  int language;
  int getLanguage() const { return language; }
} I18N;
struct Target {
  fui::DeviceContext deviceContext() const {
    fui::DeviceContext device;
    device.width = renderer.w;
    device.height = renderer.h;
    int t, r, b, l;
    renderer.getOrientedViewableTRBL(&t, &r, &b, &l);
    device.safeArea = {int16_t(t), int16_t(r), int16_t(b), int16_t(l)};
    return device;
  }
};
Target makeUiTarget(const GfxRenderer&) { return {}; }
struct BaseTheme {
  static constexpr int HEADER_STATUS_TOP = 10;
  static fui::Rect headerBand(const GfxRenderer&, fui::Rect, fui::HeaderProps&);
};
int headerBandTopShift() { return BaseTheme::HEADER_STATUS_TOP - GUI.m.topPadding; }
auto refreshSharedUiThemeTokens(int16_t line) {
  auto tokens = fui::themeTokensForLineHeight(line);
  tokens.controlRadius = GUI.m.controlRadius;
  return tokens;
}
#include "../net1/band.inc"
#include "../net1/search.inc"

namespace frozen {
#include "frozen.inc"
}
#include "candidate.inc"

extern "C" void prepare(int panel, int turn, int theme, int touch, int offset, int bezel) {
  renderer = {panel ? 480 : 528, panel ? 800 : 792, turn, bezel};
  if (turn & 1) std::swap(renderer.w, renderer.h);
  GUI.kind = theme;
  GUI.m = metrics[theme];
  if (touch) GUI.m.buttonHintsHeight = 0;
  mappedInputManager.touch = touch;
  BoardConfig::ACTIVE.headerOffsetY = offset;
  I18N.language = 2 + turn + touch;
}
extern "C" uint8_t expected(XpUiCatalogLayout* c, XpUiWifiLayout* w, uint8_t page, bool notice, int16_t line,
                            int16_t drop) {
  frozen::WifiPhysical::screenFacts(nullptr, w);
  const auto kind = frozen::fillLayout(c, page, notice);
  frozen::tokens(c, line);
  c->search_button = searchButtonRect(drop, line);
  return kind;
}
