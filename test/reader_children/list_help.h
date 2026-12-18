#pragma once
#include <SdCardFont.h>
#include <xp_page_paint.h>

extern "C" void xp_app_test_text_paint(const XpAppResources*, const XpUiCommand*, XpUiRect, XpAppText);
extern "C" uint8_t xp_native_render_target(XpPageTarget* out, XpUiPaint*) {
  target->pageTarget(*out, false);
  return target->getFontCacheManager() != nullptr;
}

static bool shiftHelp;
static XpAppResources listResources() {
  static const auto base = percentResources();
  auto r = base;
  r.theme_snapshot = [](XpAppTheme* theme, XpUiUtilityFacts*) {
    *theme = {};
    theme->screen.w = target->getScreenWidth();
    theme->tiny_font = SMALL_FONT_ID;
    theme->side_padding = UITheme::getInstance().getMetrics().contentSidePadding;
  };
  r.text_draw = [](const XpUiCommand* c, XpUiRect clip, XpAppText text) {
    if (c->resource != XP_UI_READER_HELP) return base.text_draw(c, clip, text);
    assert(text.data[text.len] == 0);
    auto help = *c;
    if (shiftHelp) ++help.rect.y;
    xp_app_test_text_paint(&base, &help, clip, text);
  };
  return r;
}

static void installHelpFont(SdCardFont& sd, const char* file, bool primary) {
  assert(sd.load(file));
  const int id = primary ? SMALL_FONT_ID : -99;
  target->insertFont(id, EpdFontFamily(sd.getEpdFont(0), sd.getEpdFont(1), sd.getEpdFont(2), sd.getEpdFont(3)));
  target->registerSdCardFont(id, &sd);
  if (!primary) target->setFallbackFont(SMALL_FONT_ID, id);
}
