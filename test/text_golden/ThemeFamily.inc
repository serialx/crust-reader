// Use the SDK list with the firmware's token builder and the same renderer as
// the frozen parent painters. Keep the display at its native pixel dimensions.
#include <FreeInkApp.h>

#include "components/icons/cover.h"
#include "family_methods.inc"

static int themeFamily(bool fault) {
  for (int width : {792, 800}) {
    HalDisplay display;
    display.profileWidth = width;
    display.profileHeight = width == 792 ? 528 : 480;
    GfxRenderer gfx(display);
    gfx.begin();
    static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
    for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) gfx.insertFont(id, EpdFontFamily(&regular, &bold));
    FontDecompressor decompressor;
    assert(decompressor.init());
    FontCacheManager cache(gfx.getFontMap(), gfx.getSdCardFonts(), gfx.getTtfFonts());
    cache.setFontDecompressor(&decompressor);
    gfx.setFontCacheManager(&cache);
    int kind = -1;
    for (auto* m :
         {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values, &RoundedRaffMetrics::values}) {
      ++kind;
      UITheme::metrics = m;
      for (int angle = 0; angle < 4; ++angle) {
        gfx.setOrientation(static_cast<GfxRenderer::Orientation>(angle));
        gfx.setClipRect(0, 0, gfx.getScreenWidth(), gfx.getScreenHeight());
        for (bool inverted : {false, true}) {
          display.inverted = inverted;
          display.pixels.fill(0x99);
          uint64_t digest = 14695981039346656037ULL;
          const auto snapshot = [&] {
            for (size_t i = 0; i < display.getBufferSize(); ++i)
              digest = (digest ^ display.pixels[i]) * 1099511628211ULL;
          };
          for (bool touch : {false, true}) {
            gpio.touch = touch;
            auto target = header_fixture::makeUiTarget(gfx);
            const auto device = target.deviceContext();
            const fui::InputSnapshot input{};
            fui::InteractionBuffer<4> controls;
            fui::Frame<4> frame(target, device, input, controls);
            const auto tokens = uiThemeTokens(gfx.getLineHeight(UI_12_FONT_ID));
            fui::Screen<4> screen(frame, tokens);
            const fui::ListItem rows[] = {{"Books"}, {"Selected", "Title"}, {"ABC", nullptr, "RTL"}};
            screen.list(rows, 3, 1, 1);
            snapshot();
          }
          const Rect caption{10, 180, gfx.getScreenWidth() - 20, 44};
          if (kind == 1 || kind == 2) {
            LyraThemeDrawSubHeader(gfx, caption, "Title", "2/3");
          } else {
            drawSubHeader(gfx, caption, "Title", "2/3");
          }
          BaseTheme::drawCoverPlaceholder(gfx, Rect{10, 240, 96, 144});
          BaseTheme::drawCoverPlaceholder(gfx, Rect{115, 240, 35, 107});
          if (fault && width == 800 && angle == 3 && inverted && kind == 2) display.pixels[1] ^= 1;
          snapshot();
          const char* message = "Loading";
          BaseTheme::paintPopup(gfx, message, BaseTheme::popupBounds(gfx, message));
          snapshot();
          std::printf("panel %d %d %d %d %016llx\n", width, kind, angle, inverted, (unsigned long long)digest);
        }
      }
    }
  }
  return 0;
}
