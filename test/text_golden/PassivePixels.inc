// Compare the passive Rust layout with the frozen SDK painter, on the same
// physical target. The test driver supplies recording operations on stdin.
#include "components/icons/listIcons.h"
#include "components/icons/search32.h"

static GfxRenderer* passiveDisplay;
#define renderer (*passiveDisplay)
#include "passive_metrics.inc"
#undef renderer

template <typename Hit>
static void replayHeader(GfxRenderer& gfx, fui::GfxRendererTarget& target, int kind, XpUiRect box, XpUiRect clip,
                         const HeaderSample& sample, const char* title, const char* trailing, bool search, int library,
                         bool publish, Hit hit) {
  passiveDisplay = &gfx;
  const auto& tokens = fixtureHeaderTokens();
  char level[8];
  snprintf(level, sizeof(level), "%u%%", unsigned(sample.percentage));
  HeaderMeasures a{box};
  const bool definition = library == -3;
  xp_native_header_measure(&a, title, trailing, definition ? nullptr : level, definition ? nullptr : sample.clock,
                           false, clip);
  printf("passive %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d %d\n", kind,
         title != nullptr, trailing != nullptr, search, sample.percentage, sample.charging, *sample.clock != 0, box.y,
         box.w, box.h, a.left, a.right, a.corner, a.offset, a.drop, a.line, a.titleInk.y, a.titleInk.h, a.clockInk.y,
         a.clockInk.w, a.clockInk.h, a.percentInk.y, a.percentInk.w, a.percentInk.h, a.trailingWidth, a.labelLine,
         a.showPercent);
  printf("%d %d %d %d %d %d\n", a.touch, library, publish, a.screen.w, a.screen.h, a.minTouch);
  fflush(stdout);

  for (;;) {
    int op;
    assert(scanf("%d", &op) == 1);
    if (!op) break;
    int x, y, b, h;
    assert(scanf("%d%d%d%d", &x, &y, &b, &h) == 4);
    if (op == 1)
      gfx.fillRect(x, y, b, h);
    else if (op == 2)
      gfx.fillRect(x, y, b, h, false);
    else if (op == 3)
      gfx.drawRect(x, y, b, h);
    else if (op == 4) {
      int u, v, r, s;
      assert(scanf("%d%d%d%d", &u, &v, &r, &s) == 4);
      int left, top, w, height;
      assert(scanf("%d%d%d%d", &left, &top, &w, &height) == 4);
      xp_native_header_actions({int16_t(x), int16_t(y), int16_t(b), int16_t(h)},
                               {int16_t(u), int16_t(v), int16_t(r), int16_t(s)},
                               {int16_t(left), int16_t(top), int16_t(w), int16_t(height)}, library >= 0, publish);
    } else if (op == 9) {
      int id;
      assert(scanf("%d", &id) == 1);
      hit(id, XpUiRect{int16_t(x), int16_t(y), int16_t(b), int16_t(h)});
    } else {
      const char* labels[] = {title, trailing, level, sample.clock};
      auto style = op == 5 ? tokens.titleText : tokens.smallText;
      int align;
      assert(scanf("%d", &align) == 1);
      style.align = static_cast<fui::TextAlign>(align);
      target.text({int16_t(x), int16_t(y), int16_t(b), int16_t(h)}, labels[op - 5], style);
    }
  }
}

static void passivePanel(int width, int height) {
  HalDisplay panel;
  panel.profileWidth = width;
  panel.profileHeight = height;
  GfxRenderer gfx(panel);
  gfx.begin();
  passiveDisplay = &gfx;
  static EpdFont regular(&ubuntu_10_regular), bold(&ubuntu_10_bold);
  for (int id : {UI_10_FONT_ID, UI_12_FONT_ID, SMALL_FONT_ID}) gfx.insertFont(id, EpdFontFamily(&regular, &bold));
  FontDecompressor decompressor;
  assert(decompressor.init());
  FontCacheManager cache(gfx.getFontMap(), gfx.getSdCardFonts(), gfx.getTtfFonts());
  cache.setFontDecompressor(&decompressor);
  gfx.setFontCacheManager(&cache);
  fui::GfxRendererTarget target(gfx);
  target.setFont(fui::GfxRendererTarget::FONT_SMALL, SMALL_FONT_ID);
  target.setFont(fui::GfxRendererTarget::FONT_LABEL, SMALL_FONT_ID);
  target.setFont(fui::GfxRendererTarget::FONT_TITLE, UI_12_FONT_ID);
  const ThemeMetrics* styles[] = {&BaseMetrics::values, &LyraMetrics::values, &Lyra3CoversMetrics::values,
                                  &RoundedRaffMetrics::values};
  BoardConfig::ACTIVE = {{3, 5, 7, 9}, 2, 16, 0, 0};
  for (int kind = 0; kind < 4; ++kind) {
    const auto& m = *styles[kind];
    UITheme::metrics = &m;
    auto& tokens = fixtureHeaderTokens();
    tokens.headerSidePadding = m.headerSidePadding;
    tokens.headerHeight = m.headerHeight;
    tokens.headerUnderline = m.headerUnderlineSize;
    tokens.headerTitleAlign = static_cast<fui::TextAlign>(m.headerTitleAlign);
    for (int o = 0; o < 4; ++o) {
      gfx.setOrientation(static_cast<GfxRenderer::Orientation>(o));
      const int w = gfx.getScreenWidth();
      for (bool inverted : {false, true}) {
        panel.inverted = inverted;
        for (int k = 0; k < 16; ++k) {
          const char* titles[] = {nullptr, "", "A title", "שלום é العربية"};
          const char* title = titles[k % 4];
          if (!title && kind == 3) continue;
          const char* trailing = k & 4 ? (k & 1 ? "" : "3/8") : nullptr;
          gpio.touch = k & 2;
          const bool search = k & 8;
          const XpUiRect box{0, int16_t(m.topPadding), int16_t(w), int16_t(k & 1 ? 48 : 84)};
          const XpUiRect clip{int16_t(k & 1 ? 31 : 0), 0, int16_t(w), int16_t(k & 1 ? 54 : 100)};
          HeaderSample sample{uint16_t(k * 7), bool(k & 4), "12:34"};
          if (k % 5 == 0) sample.clock[0] = 0;
          SETTINGS.hideBatteryPercentage = k % 3 ? CrossPointSettings::HIDE_BATTERY_PERCENTAGE::SHOW
                                                 : CrossPointSettings::HIDE_BATTERY_PERCENTAGE::HIDE_ALWAYS;
          gfx.setClipRect(0, 0, w, gfx.getScreenHeight());
          PreparedHeader original;
          original.capture(gfx, Rect(box.x, box.y, box.w, box.h), title, trailing, true, &sample);
          if (search) original.setTrailingIcon(fui::bitmapFromIcon(icon_search_32));
          gfx.setClipRect(clip.x, clip.y, clip.w, clip.h);
          panel.pixels.fill(0x99);
          original.paint(gfx);
          const auto expected = panel.pixels;
          gfx.setClipRect(0, 0, w, gfx.getScreenHeight());
          panel.pixels.fill(0x99);
          replayHeader(gfx, target, kind, box, clip, sample, title, trailing, search, -1, false,
                       [](int, XpUiRect) { std::abort(); });
          if (expected != panel.pixels) {
            fprintf(stderr, "Passive header mismatch %d %d theme %d orientation %d inverted %d case %d byte %td\n",
                    width, height, kind, o, inverted, k,
                    std::mismatch(expected.begin(), expected.end(), panel.pixels.begin()).first - expected.begin());
            std::abort();
          }
          panel.pixels[0] ^= 1;
          assert(expected != panel.pixels);
        }
      }
    }
  }
}
