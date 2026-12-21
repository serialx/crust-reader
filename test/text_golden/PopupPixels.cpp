#include <BoardConfig.h>
#include <FontCacheManager.h>
#include <FontDecompressor.h>
#include <GfxRenderer.h>
#include <SdCardFont.h>
#include <builtinFonts/all.h>
#include <components/icons/bookmark.h>
#include <fontIds.h>
#include <xp_app.h>
#include <xp_page_paint.h>

#include <algorithm>
#include <array>
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <iostream>
#include <string>

#include "../panel_reference/PageTargetBands.h"
#include "Trace.h"
static GfxRenderer* target;
static const XpGlyphTarget* bandOverride;
#include "popup_native.inc"
extern "C" void xp_app_test_popup(const XpAppPopupFacts*, XpAppText, XpUiRect*, int32_t, uint8_t);
extern "C" uint8_t xp_native_render_target(XpPageTarget* out) {
  target->pageTarget(*out, false);
  if (bandOverride) out->glyphs = *bandOverride;
  return target->getFontCacheManager() != nullptr;
}
void textGoldenGlyph(const EpdFontFamily&, uint32_t, int, int, EpdFontFamily::Style) {}
void textGoldenScaled(int, uint32_t, int, int, EpdFontFamily::Style) {}
struct Side {
  HalDisplay display;
  GfxRenderer renderer{display};
  FontCacheManager cache{renderer.getFontMap()};
  SdCardFont sd;
  Side(const char* font, bool primary) {
    renderer.begin();
    static EpdFont small(&ubuntu_12_regular), bold(&ubuntu_12_bold), estimate(&ubuntu_10_regular);
    renderer.insertFont(UI_12_FONT_ID, EpdFontFamily(&small, &bold));
    renderer.insertFont(UI_10_FONT_ID, EpdFontFamily(&estimate));
    renderer.setFontCacheManager(&cache);
    if (font) {
      assert(sd.load(font));
      renderer.insertFont(-99, EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
      renderer.registerSdCardFont(-99, &sd);
      renderer.setFallbackFont(UI_12_FONT_ID, -99);
      if (primary) {
        renderer.insertFont(UI_12_FONT_ID,
                            EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
        renderer.registerSdCardFont(UI_12_FONT_ID, &sd);
      }
    }
  }
  void orient(int orientation) {
    renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
    renderer.setClipRect(0, 0, renderer.getScreenWidth(), renderer.getScreenHeight());
  }
};
static size_t comparisons = 0;
static void compare(const std::array<uint8_t, HalDisplay::BUFFER_SIZE>& expected,
                    const std::array<uint8_t, HalDisplay::BUFFER_SIZE>& actual, const char* phase, size_t test) {
  if (expected != actual) {
    auto i = std::mismatch(expected.begin(), expected.end(), actual.begin()).first - expected.begin();
    std::cerr << "case " << test << " " << phase << " first byte " << i << " expected " << int(expected[i])
              << " actual " << int(actual[i]) << "\n";
    std::abort();
  }
  ++comparisons;
}
static void checkProgressBands(Side& native, Side& rust, const BaseTheme& painter, const XpAppPopupFacts& facts,
                               XpAppText message, const Rect& layout, XpUiRect rect) {
  const auto backing = native.display.pixels;
  painter.fillPopupProgress(native.renderer, layout, 50);
  const bool ignoreOrigin = std::getenv("POPUP_PROGRESS_IGNORE_STRIP_ORIGIN") != nullptr;
  checkPageTargetBands(rust, native.display.pixels, bandOverride, [&] {
    auto strip = *bandOverride;
    std::copy_n(backing.data() + strip.originY * HalDisplay::DISPLAY_WIDTH_BYTES, strip.bufferLen, strip.buffer);
    // Negative control: only the progress painter sees an incorrect strip origin.
    if (ignoreOrigin) strip.originY = 0;
    bandOverride = &strip;
    xp_app_test_popup(&facts, message, &rect, 50, 1);
  });
  native.display.pixels = rust.display.pixels = backing;
}
int main(int argc, char** argv) {
  Side native(argc > 1 ? argv[1] : nullptr, argc > 2), rust(argc > 1 ? argv[1] : nullptr, argc > 2);
  BaseTheme painter;
  size_t test = 0;
  const std::array<std::string, 7> messages{
      "Loading...",         "", " ", "한글 읽기", "עברית العربية", "A long loading message that passes the screen edge",
      std::string(160, 'W')};
  // Lyra3Covers inherits Lyra's popup metrics.
  for (const auto& metrics : {baseMetrics, lyraMetrics, lyraMetrics, roundedMetrics})
    for (int orientation = 0; orientation < 4; ++orientation)
      for (bool inverted : {false, true})
        for (bool scan : {false, true})
          for (const auto& text : messages) {
            GUI.metrics = metrics;
            native.orient(orientation);
            rust.orient(orientation);
            native.display.inverted = rust.display.inverted = inverted;
            auto exercise = [&] {
              ++test;
              native.display.pixels.fill(0x69);
              rust.display.pixels.fill(0x69);
              auto expected = painter.drawPopup(native.renderer, text.c_str());
              target = &rust.renderer;
              XpAppPopupFacts facts{};
              readFacts(&facts);
              XpAppText message{reinterpret_cast<const uint8_t*>(text.data()), text.size()};
              XpUiRect actual{};
              xp_app_test_popup(&facts, message, &actual, 0, 0);
              assert(expected.x == actual.x && expected.y == actual.y && expected.width == actual.w &&
                     expected.height == actual.h);
              compare(native.display.pixels, rust.display.pixels, "popup", test);
              if (!scan && text == messages.front()) {
                checkPageTargetBands(rust, native.display.pixels, bandOverride,
                                     [&] { xp_app_test_popup(&facts, message, &actual, 0, 0); });
              }
              // The empty message has zero bar width; the long message clips the bar at the screen edges.
              if (!scan && (text == messages.front() || text.empty() || text == messages.back())) {
                const int barWidth = expected.width - 2 * metrics.popupMarginX;
                if (text.empty()) assert(barWidth == 0);
                if (text == messages.back()) assert(barWidth > native.renderer.getScreenWidth());
                checkProgressBands(native, rust, painter, facts, message, expected, actual);
              }
              for (int value : {-20, -1, 0, 1, 50, 99, 100, 101, 140}) {
                painter.fillPopupProgress(native.renderer, expected, value);
                xp_app_test_popup(&facts, message, &actual, value, 1);
                compare(native.display.pixels, rust.display.pixels, "progress", test);
              }
              // Invalid/empty progress geometry still performs no pixel writes.
              for (int width : {-1, 0, metrics.popupMarginX * 2}) {
                Rect empty{5, 6, width, 0};
                XpUiRect er{5, 6, static_cast<int16_t>(width), 0};
                painter.fillPopupProgress(native.renderer, empty, 50);
                xp_app_test_popup(&facts, message, &er, 50, 1);
                compare(native.display.pixels, rust.display.pixels, "empty progress", test);
              }
            };
            if (scan) {
              auto ns = native.cache.createPrewarmScope();
              auto rs = rust.cache.createPrewarmScope();
              exercise();
              ns.endScanAndPrewarm();
              rs.endScanAndPrewarm();
              exercise();
            } else
              exercise();
          }
  // Force a fractional top that rounds up but must truncate. Cut through the left
  // edge of the body and bar while leaving the right end visible for 101%.
  for (const auto& metrics : {baseMetrics, roundedMetrics}) {
    GUI.metrics = metrics;
    native.orient(0);
    rust.orient(0);
    GUI.metrics.popupTopOffsetRatio = 37.75f / native.renderer.getScreenHeight();
    const std::string text = "Loading a book";
    const auto bounds = BaseTheme::popupBounds(native.renderer, text.c_str());
    assert(bounds.y == 37 && bounds.width - 2 * metrics.popupMarginX >= 100);
    for (auto* side : {&native, &rust}) {
      const int left = bounds.x + metrics.popupMarginX + 3;
      side->renderer.setClipRect(left, 0, side->renderer.getScreenWidth() - left, side->renderer.getScreenHeight());
      side->display.pixels.fill(0x69);
    }
    target = &rust.renderer;
    XpAppPopupFacts facts{};
    readFacts(&facts);
    XpAppText message{reinterpret_cast<const uint8_t*>(text.data()), text.size()};
    XpUiRect actual{};
    BaseTheme::paintPopup(native.renderer, text.c_str(), bounds);
    xp_app_test_popup(&facts, message, &actual, 0, 0);
    assert(bounds.x == actual.x && bounds.y == actual.y && bounds.width == actual.w && bounds.height == actual.h);
    compare(native.display.pixels, rust.display.pixels, "fractional clipped popup", ++test);
    for (int value : {-1, 0, 1, 99, 100, 101}) {
      // Start each sample on contrasting pixels so previous fills cannot hide an outline or a short fill.
      native.display.pixels.fill(metrics.popupProgressFillInverted ? 0xff : 0);
      rust.display.pixels = native.display.pixels;
      BaseTheme::paintPopupProgress(native.renderer, bounds, value);
      xp_app_test_popup(&facts, message, &actual, value, 1);
      compare(native.display.pixels, rust.display.pixels, "clipped progress", test);
    }
    GUI.metrics.popupProgressBarHeight = 0;
    readFacts(&facts);
    for (int value : {-1, 0, 1, 99, 100, 101}) {
      const auto unchanged = native.display.pixels;
      painter.fillPopupProgress(native.renderer, bounds, value);
      xp_app_test_popup(&facts, message, &actual, value, 1);
      assert(native.display.pixels == unchanged);
      compare(unchanged, rust.display.pixels, "zero height progress", test);
    }
  }
  std::cout << "popup cases=" << test << " exact comparisons=" << comparisons << "\n";
}
