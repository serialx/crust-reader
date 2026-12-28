#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <FreeInkUIIcon.h>
#include <PreparedGfxTarget.h>
#include <builtinFonts/all.h>
#include <xp_button_hints.h>
#include <xp_hal.h>
#include <xp_page_paint.h>

#include <algorithm>
#include <cassert>
#include <cstring>

#include "../ui_runtime/app_leaves.h"
#include "ParentHeader.h"
#include "ScreenHeap.h"
#include "SdGlyphGuard.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UIScale.h"
#include "components/icons/headerIcons.h"

namespace fui = freeink::ui;
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}
#include "HeaderFixtureHardware.h"
#include "clock_methods.inc"
void testWrappedHeader(const fui::DrawTarget&) {}
constexpr int cornerRadius = 6, hPaddingInSelection = 8, kBottomRadius = 15, kGuideFontId = SMALL_FONT_ID;
#include "HintParent.inc"
#include "theme_footers.inc"

static GfxRenderer* target;
extern "C" uint8_t xp_native_render_target(XpPageTarget* page) {
  target->pageTarget(*page, false);
  return target->getFontCacheManager() != nullptr;
}
extern "C" void xp_app_test_popup(const XpAppPopupFacts*, XpAppText, XpUiRect*, int32_t, uint8_t);

static void popup(GfxRenderer& r, bool rust) {
  constexpr char message[] = "Loading...";
  if (!rust) {
    BaseTheme::paintPopup(r, message, BaseTheme::popupBounds(r, message));
    return;
  }
  target = &r;
  const auto& m = UITheme::getInstance().getMetrics();
  XpAppPopupFacts facts{};
  auto& layout = facts.layout;
  layout.screen = {0, 0, int16_t(r.getScreenWidth()), int16_t(r.getScreenHeight())};
  layout.font = UI_12_FONT_ID;
  layout.margin_x = m.popupMarginX;
  layout.margin_y = m.popupMarginY;
  layout.frame = m.popupFrameThickness;
  layout.radius = m.popupCornerRadius;
  layout.text_y = m.popupTextBaselineOffsetY;
  layout.top_ratio = m.popupTopOffsetRatio;
  layout.bold = m.popupTextBold;
  layout.inverted = m.popupTextInverted;
  XpUiRect bounds{};
  xp_app_test_popup(&facts, {reinterpret_cast<const uint8_t*>(message), sizeof(message) - 1}, &bounds, 0, 0);
}

extern "C" void xp_app_test_hints(const XpAppResources*, XpPageTarget*, const XpButtonHintFacts*, const XpAppText*,
                                  size_t, const XpUiRect*, XpUiPlan*);

#include "DrawFacts.inc"
#include "DrawGeometry.inc"
#ifdef DRAW_PANEL_TRACE
#include "DrawPanel.inc"
#endif
#include "DrawCursor.inc"

int main(int argc, char** argv) {
  auto& panel = draw::panel;
  static auto& r = draw::renderer;
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) r.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(r.getFontMap(), r.getSdCardFonts(), r.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  r.setFontCacheManager(&cache);
  auto app = appTestResources();
  app.text_width = [](XpAppText t, int32_t font, uint8_t) -> int32_t {
    return r.getTextWidth(font, t.len ? reinterpret_cast<const char*>(t.data) : "");
  };
  app.line_height = [](int32_t font) -> int32_t { return r.getLineHeight(font); };
  if (argc == 2) {
    panel.profileWidth = 792;
    panel.profileHeight = 528;
    r.begin();
    if (!strcmp(argv[1], "geometry")) return draw::geometry();
#ifdef DRAW_PANEL_TRACE
    if (!strcmp(argv[1], "panel")) return draw::panelScript(792, 528);
    if (!strcmp(argv[1], "panel-x4")) return draw::panelScript(800, 480);
    if (!strcmp(argv[1], "panel-a4")) return draw::panelScript(768, 552);
#endif
    if (!strcmp(argv[1], "cursor")) return draw::cursor();
    if (!strcmp(argv[1], "facts")) {
      draw::facts(r, panel, app);
      return 0;
    }
    return 2;
  }
  int frames = 0;
  for (bool card : {false, true})
    for (int width : {792, 800}) {
      panel.profileWidth = width;
      panel.profileHeight = width == 792 ? 528 : 480;
      r.begin();
      for (uint8_t theme : {0, 1, 2, 3}) {
        const ThemeMetrics* metrics[] = {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values,
                                         &RoundedRaffMetrics::values};
        UITheme::metrics = metrics[theme];
        const auto native = theme == 0   ? drawBaseHints
                            : theme == 3 ? RoundedRaffThemeDrawButtonHints
                                         : LyraThemeDrawButtonHints;
        for (uint8_t o : {0, 1, 2, 3})
          for (bool inverted : {false, true}) {
            panel.inverted = inverted;
            r.setOrientation(static_cast<GfxRenderer::Orientation>(o));
            const int w = panel.profileHeight, h = panel.profileWidth;
            const XpUiRect clips[] = {{0, int16_t(h - 22), int16_t(w), 22},
                                      {0, 0, 22, int16_t(w)},
                                      {0, 0, int16_t(w), 22},
                                      {int16_t(h - 22), 0, 22, int16_t(w)}};
            parent::GUI.drawButtonHints = native;
            for (bool touch : {false, true}) {
              gpio.touch = touch;
              enum class Mode { Keyboard, Directional, Clip, Image, Erase, Confirmation, Dialog, Popup };
              for (Mode mode : {Mode::Keyboard, Mode::Directional, Mode::Clip, Mode::Image, Mode::Erase,
                                Mode::Confirmation, Mode::Dialog, Mode::Popup}) {
                if (card && mode != Mode::Image) continue;
                const bool image = mode == Mode::Image || mode == Mode::Erase;
                const bool directional = mode == Mode::Directional;
                const bool utility = mode == Mode::Confirmation || mode == Mode::Dialog;
                const bool clipped = mode == Mode::Clip || utility;
                r.setRenderMode(mode == Mode::Erase ? GfxRenderer::GRAYSCALE_LSB : GfxRenderer::BW);
                const char* text[] = {
                    "Back", image ? "Set sleep cover" : "Select", image ? "<" : "Left", image ? "" : "Right", "Up",
                    "Down"};
                if (utility) {
                  text[2] = "Up";
                  text[3] = "Down";
                }
                if (mode == Mode::Dialog) text[1] = "";
                XpAppText input[6]{};
                for (int i = 0; i < 6; ++i) input[i] = {reinterpret_cast<const uint8_t*>(text[i]), strlen(text[i])};
                uint8_t order[]{0, 1, 2, 3};
                do {
                  const bool follow = mode != Mode::Keyboard;
                  XpButtonHintFacts facts{UI_10_FONT_ID,
                                          SMALL_FONT_ID,
                                          {0, 1, 2, 3},
                                          {},
                                          theme,
                                          uint8_t(gpio.touch ? 0 : 40),
                                          uint8_t(follow),
                                          0,
                                          0};
                  const char* mapped[4]{};
                  for (int physical = 0; physical < 4; ++physical) {
                    auto role = order[physical];
                    facts.roles[role] = physical;
                    if (role >= 2 && follow) {
                      if (o >= 2) role = 5 - role;
                      if (directional && o % 2) role += 2;
                    }
                    mapped[physical] = text[role];
                  }
                  r.setClipRect(0, clipped ? h - 22 : 0, w, clipped ? 22 : h);
                  panel.pixels.fill(0x69);
                  parent::mappedInputManager = {order, o >= 2};
                  const auto previous = r.getClipRect();
                  if (!card) {
                    if (utility)
                      parent::drawReaderUtilityFooter(r, parent::mappedInputManager, clips[o], input);
                    else if (image)
                      parent::drawImageHints(r, 3);
                    else
                      native(r, mapped[0], mapped[1], mapped[2], mapped[3]);
                    assert(previous == r.getClipRect() && o == r.getOrientation());
                    if (image) {
                      assert(parent::edge(panel));
                      panel.pixels[panel.getDisplayWidthBytes() - 9] ^= 1;
                      assert(!parent::edge(panel));
                      panel.pixels[panel.getDisplayWidthBytes() - 9] ^= 1;
                    }
                    if (mode == Mode::Popup) popup(r, false);
                  }
                  auto expected = panel.pixels;
                  // Recorded footers inherit the scene clip in the reader's orientation.
                  r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
                  const auto before = r.getClipRect();
                  const auto draw = [&](XpUiPlan* plan = nullptr) {
                    XpPageTarget target{};
                    r.pageTarget(target, false);
                    xp_app_test_hints(&app, &target, &facts, input, directional ? 6 : 4, clipped ? &clips[o] : nullptr,
                                      plan);
                    assert(before == r.getClipRect() && r.getOrientation() == o);
                  };
                  if (!card) {
                    panel.pixels.fill(0x69);
                    draw();
                    if (mode == Mode::Popup) popup(r, true);
                    assert(panel.pixels == expected);
                    panel.pixels[0] ^= 1;
                    assert(panel.pixels != expected);
                  }
                  if (card) {
                    // The viewer preflights once. Replay the recorded operations
                    // over the picture in the same 16-row strips as edge capture.
                    auto* fonts = r.getFontMap().raw();
                    for (bool rust : {false, true}) {
                      // The glyph guard expects a nonempty draw. Hidden passes
                      // instead require every byte of the picture to survive.
                      if (!touch) sdGuard::begin(r, "Image hints", w);
                      auto* plan = xp_ui_plan_create(h, w, 24 * 1024);
                      assert(plan && xp_font_files_begin(fonts));
                      {
                        GfxRenderer::RecordScope record(r, *plan);
                        if (rust) {
                          draw(plan);
                        } else {
                          r.setClipRect(0, 0, w, h);
                          parent::drawImageHints(r, 3);
                          r.setClipRect(0, 0, r.getScreenWidth(), r.getScreenHeight());
                        }
                      }
                      assert(xp_font_screen_load_pixels(fonts, XP_PIXELS_OVER_LIST, plan) == XP_FONT_SCREEN_BOUND);
                      assert(xp_ui_plan_ready(plan));
                      XpPageTarget page{};
                      r.pageTarget(page, false);
                      auto& band = page.glyphs;
                      panel.pixels.fill(0x69);
                      sdGuard::forbidReads(true);
                      assert(xp_font_screen_pin_resident(fonts));
                      band.strip = 1;
                      for (band.originY = 0; band.originY < band.height; band.originY += 16) {
                        band.rows = std::min(16, band.height - band.originY);
                        band.buffer = panel.pixels.data() + band.originY * band.stride;
                        band.bufferLen = band.rows * band.stride;
                        assert(xp_ui_plan_replay(plan, &band));
                      }
                      assert(xp_font_screen_end(fonts));
                      xp_ui_plan_drop(plan);
                      sdGuard::forbidReads(false);
                      if (!touch)
                        sdGuard::finish();
                      else
                        assert(
                            std::all_of(panel.pixels.begin(), panel.pixels.end(), [](uint8_t b) { return b == 0x69; }));
                      if (rust)
                        assert(panel.pixels == expected);
                      else
                        expected = panel.pixels;
                    }
                  }
                  if (card) continue;
                  PreparedScreenText prepared(r);
                  prepared.beginPreparation();
                  facts.prepared = 1;
                  draw();
                  assert(prepared.finishPass() && prepared.beginBand());
                  facts.replaying = 1;
                  panel.pixels.fill(0x69);
                  draw();
                  assert(prepared.finishPass());
                  if (mode == Mode::Popup) popup(r, true);
                  assert(panel.pixels == expected);
                  ++frames;
                } while (std::next_permutation(order, order + 4));
              }
            }
          }
      }
    }
  sdGuard::summary();
  assert(frames == 2 * 4 * 4 * 2 * 2 * 8 * 24);
}
