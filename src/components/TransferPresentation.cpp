#include <GfxRenderer.h>
#include <xp_ui_network.h>

#include "UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;

extern "C" uint8_t xp_transfer_layout(XpUiCalibreLayout* out) {
  out->screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                 static_cast<int16_t>(renderer.getScreenHeight())};
  out->font10 = UI_10_FONT_ID;
  out->font12 = UI_12_FONT_ID;
  out->small_font = SMALL_FONT_ID;
  return GUI.homeThemeKind();
}
