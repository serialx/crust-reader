// Draw through the native renderer. Observe the cut made by each frozen call,
// including the right label (even when empty) before the left one.
struct CaptionRenderer : GfxRenderer {
  using GfxRenderer::GfxRenderer;
  FILE* trace = nullptr;
  // A band consumes the prepared labels and the recorded rule. It must not
  // call the fitter or read the text again.
  int labels = 0;
  XpUiRect rule{};

  std::string truncatedText(int font, const char* text, int limit, EpdFontFamily::Style style) const {
    auto cut = GfxRenderer::truncatedText(font, text, limit, style);
    if (trace) {
      std::fprintf(trace, "cut %d %d %d %d %zu %s\n", font, limit, getTextWidth(font, text, style),
                   getTextWidth(font, cut.c_str(), style), cut.size(), cut.c_str());
    }
    return cut;
  }
};

#include "caption_methods.inc"

extern "C" bool render_caption(uint8_t kind, XpUiRect rect, int16_t screenWidth, bool help, const char* left,
                               const char* right, void* context, int (*width)(void*, int, const char*),
                               void (*draw)(void*, int, int, int16_t, int16_t, const char*, const char*),
                               void (*line)(void*, XpUiRect));

static void rustCaption(CaptionRenderer& renderer, int kind, Rect rect, bool help, const char* left,
                        const char* right) {
  renderer.labels = 0;
  renderer.rule = {};
  XpUiRect r{int16_t(rect.x), int16_t(rect.y), int16_t(rect.width), int16_t(rect.height)};
  assert(render_caption(
      kind, r, renderer.getScreenWidth(), help, left, right, &renderer,
      [](void* ctx, int font, const char* text) {
        return static_cast<CaptionRenderer*>(ctx)->getTextWidth(font, text);
      },
      [](void* ctx, int font, int limit, int16_t x, int16_t y, const char* input, const char* cut) {
        auto& g = *static_cast<CaptionRenderer*>(ctx);
        if (g.trace)
          std::fprintf(g.trace, "cut %d %d %d %d %zu %s\n", font, limit, g.getTextWidth(font, input),
                       g.getTextWidth(font, cut), std::strlen(cut), cut);
        ++g.labels;
        g.drawText(font, x, y, cut);
      },
      [](void* ctx, XpUiRect r) {
        static_cast<CaptionRenderer*>(ctx)->rule = r;
        static_cast<CaptionRenderer*>(ctx)->drawLine(r.x, r.y + r.h - 1, r.x + r.w - 1, r.y + r.h - 1, true);
      }));
}

static void captionPanel(FILE* out, int width, int height, bool rust) {
  HalDisplay panel;
  panel.profileWidth = width;
  panel.profileHeight = height;
  assert(panel.getBufferSize() <= panel.pixels.size());
  CaptionRenderer renderer(panel);
  renderer.begin();
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) renderer.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(renderer.getFontMap(), renderer.getSdCardFonts(), renderer.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  renderer.setFontCacheManager(&cache);
  const ThemeMetrics* styles[] = {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values,
                                  &RoundedRaffMetrics::values};
  constexpr const char* mixed = "אבגדה العربية é́ נא לקרוא الطويلة é́ אבגדה العربية é́ נא לקרוא الطويلة";
  for (int kind = 0; kind < 4; ++kind) {
    UITheme::metrics = styles[kind];
    const bool lyra = kind == 1 || kind == 2;
    for (int orientation = 0; orientation < 4; ++orientation) {
      renderer.setOrientation(static_cast<GfxRenderer::Orientation>(orientation));
      const int w = renderer.getScreenWidth(), h = renderer.getScreenHeight();
      for (bool inverted : {false, true}) {
        panel.inverted = inverted;
        for (bool clipped : {false, true}) {
          const auto run = [&](bool help, const char* left, const char* right, int span) {
            const Rect rect{clipped ? 5 : 6, 37, span, 34};
            renderer.setClipRect(clipped ? 31 : 0, clipped ? 48 : 0, clipped ? w / 2 : w, clipped ? 23 : h);
            const auto clip = renderer.getClipRect();
            std::fprintf(out, "frame %d %d %d %d %d %d %d %d %d %d %d %d %d %d %s | %s\n", width, height, kind,
                         orientation, inverted, help, rect.x, rect.y, rect.width, rect.height, clip[0], clip[1],
                         clip[2], clip[3], left, right ? right : "<null>");
            const auto paint = [&] {
              if (rust)
                rustCaption(renderer, kind, rect, help, left, right);
              else if (help)
                drawHelpText(renderer, rect, left);
              else if (lyra)
                LyraThemeDrawSubHeader(renderer, rect, left, right);
              else
                drawSubHeader(renderer, rect, left, right);
              assert(renderer.getClipRect() == clip);
            };
            panel.pixels.fill(0x99);
            renderer.trace = out;
            paint();
            renderer.trace = nullptr;
            const auto expected = panel.pixels;
            const size_t bytes = panel.getBufferSize();
            std::fprintf(out, "pixels %zu\n", bytes);
            assert(std::fwrite(expected.data(), 1, bytes, out) == bytes);
            // The frozen right-label branch measures on every call. It is a
            // direct draw, never a legal prepared replay. Test both kinds of draw.
            PreparedScreenText prepared(renderer);
            if (rust || !right) {
              prepared.beginPreparation();
              paint();
              assert(prepared.finishPass());
            }
            panel.pixels.fill(0x99);
            for (int y = 0; y < height; y += 80) {
              renderer.beginStripTarget(panel.pixels.data() + y * panel.getDisplayWidthBytes(), y,
                                        std::min(80, height - y));
              if (rust || !right) assert(prepared.beginBand());
              if (rust) {
                for (int i = 0; i < renderer.labels; ++i) assert(PreparedScreenText::replayNext(renderer));
                const auto& r = renderer.rule;
                if (r.w) renderer.drawLine(r.x, r.y + r.h - 1, r.x + r.w - 1, r.y + r.h - 1, true);
                assert(renderer.getClipRect() == clip);
              } else {
                paint();
              }
              if (rust || !right) assert(prepared.finishPass());
              renderer.endStripTarget();
            }
            assert(panel.pixels == expected);
          };
          const int pad = 2 * (lyra ? LyraMetrics::values : BaseMetrics::values).contentSidePadding;
          const int fit = renderer.getTextWidth(lyra ? UI_10_FONT_ID : UI_12_FONT_ID, "Caption");
          const int right = renderer.getTextWidth(SMALL_FONT_ID, "12/34");
          for (int less : {0, 1}) {
            run(false, "Caption", nullptr, pad + fit - less);
            run(false, "Caption", "", pad + fit + (lyra ? 8 : 10) - less);
            run(false, "Caption", "12/34", pad + right - less);
            run(true, "Caption", nullptr,
                2 * styles[kind]->contentSidePadding + renderer.getTextWidth(SMALL_FONT_ID, "Caption") - less);
          }
          run(false, mixed, "12/34", 229);
          run(false, "Caption", mixed, 189);
          run(false, "", "", 1);
          run(true, mixed, nullptr, 203);
        }
      }
    }
  }
}

static int captionPixels(const char* path, bool rust = false) {
  FILE* out = std::fopen(path, "wb");
  assert(out);
  captionPanel(out, 792, 528, rust);
  captionPanel(out, 800, 480, rust);
  return std::fclose(out);
}
