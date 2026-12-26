#include <algorithm>

namespace {
bool sideEdge;
constexpr int topHintButtonY = 345;
#include "side_methods.inc"

struct Arrows {
  struct Outline {
    int kind, x, y, w, h, width, radius, corners;
  } shapes[7];
  struct Glyph {
    int byte, x, y;
  } text[2];
  int outlines, labels;

  void read(GfxRenderer& r, int kind) {
    std::printf("%d %d %d %d %d %d\n", kind, gpio.touch ? 0 : r.getScreenWidth(), sideEdge,
                r.getTextWidth(SMALL_FONT_ID, ">"), r.getTextWidth(SMALL_FONT_ID, "<"), r.getTextHeight(SMALL_FONT_ID));
    std::fflush(stdout);
    assert(std::scanf("%d%d", &outlines, &labels) == 2);
    assert(labels == (gpio.touch ? 0 : 2));
    assert(outlines == (gpio.touch ? 0 : sideEdge || kind == 1 || kind == 2 ? 2 : 7));
    for (int i = 0; i < outlines; ++i) {
      auto& s = shapes[i];
      assert(std::scanf("%d%d%d%d%d%d%d%d", &s.kind, &s.x, &s.y, &s.w, &s.h, &s.width, &s.radius, &s.corners) == 8);
    }
    for (int i = 0; i < labels; ++i) assert(std::scanf("%d%d%d", &text[i].byte, &text[i].x, &text[i].y) == 3);
  }
  void paint(GfxRenderer& r) const {
    for (int i = 0; i < outlines; ++i) {
      const auto& [kind, x, y, w, h, width, radius, corners] = shapes[i];
      if (kind == XP_UI_LINE)
        r.drawLine(x, y, x + w, y + h, width, true);
      else {
        assert(kind == XP_UI_STROKE);
        r.drawRoundedRect(x, y, w, h, width, radius, corners & 1, corners & 2, corners & 4, corners & 8, true);
      }
    }
    for (int i = 0; i < labels; ++i) {
      const char letter[]{static_cast<char>(text[i].byte), 0};
      r.drawTextRotated90CW(SMALL_FONT_ID, text[i].x, text[i].y, letter);
    }
  }
};

int sidePixels() {
  HalDisplay panel;
  GfxRenderer renderer(panel);
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  renderer.insertFont(SMALL_FONT_ID, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  for (int width : {792, 800}) {
    panel.profileWidth = width;
    panel.profileHeight = width == 792 ? 528 : 480;
    renderer.begin();
    for (int kind = 0; kind < 4; ++kind) {
      auto frozen = kind == 1 || kind == 2 ? LyraThemeSides : BaseThemeSides;
      for (int o = 0; o < 4; ++o) {
        renderer.setOrientation(static_cast<GfxRenderer::Orientation>(o));
        const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
        for (bool inverted : {false, true})
          for (bool clipped : {false, true})
            for (bool edge : {false, true})
              for (bool hidden : {false, true}) {
                panel.inverted = inverted;
                sideEdge = edge;
                gpio.touch = hidden;
                renderer.setClipRect(clipped ? 10 : 0, clipped ? (edge ? 190 : 380) : 0, clipped ? w - 25 : w,
                                     clipped ? 100 : h);
                const auto clip = renderer.getClipRect();
                Arrows arrows{};
                arrows.read(renderer, kind);
                const auto front = kind == 0   ? drawBaseHints
                                   : kind == 3 ? RoundedRaffThemeDrawButtonHints
                                               : LyraThemeDrawButtonHints;
                const char* labels[]{"Back", "Select", "Left", "Right"};
                int order[]{0, 1, 2, 3};
                // Front remaps never exchange the physical arrows.
                do {
                  panel.pixels.fill(0x99);
                  front(renderer, labels[order[0]], labels[order[1]], labels[order[2]], labels[order[3]]);
                  const auto underlay = panel.pixels;
                  frozen(renderer, ">", "<");
                  const auto reference = panel.pixels;
                  panel.pixels = underlay;
                  arrows.paint(renderer);
                  assert(panel.pixels == reference && clip == renderer.getClipRect());
                  panel.pixels[0] ^= 1;
                  assert(panel.pixels != reference);
                } while (std::next_permutation(order, order + 4));
                panel.pixels.fill(0x99);
                frozen(renderer, ">", "<");
                const auto expected = panel.pixels;
                PreparedScreenText prepared(renderer);
                prepared.beginPreparation();
                arrows.paint(renderer);
                assert(prepared.finishPass());
                panel.pixels.fill(0x99);
                for (int row = 0; row < panel.profileHeight; row += 16) {
                  renderer.beginStripTarget(panel.pixels.data() + row * panel.getDisplayWidthBytes(), row, 16);
                  assert(prepared.beginBand());
                  arrows.paint(renderer);
                  assert(prepared.finishPass());
                  renderer.endStripTarget();
                }
                assert(panel.pixels == expected && clip == renderer.getClipRect());
              }
      }
    }
  }
  return 0;
}
}  // namespace
