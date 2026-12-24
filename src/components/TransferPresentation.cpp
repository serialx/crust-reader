#include <GfxRenderer.h>
#include <xp_ui_network.h>

#include "UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;

extern "C" uint8_t xp_transfer_layout(XpUiCalibreLayout* out) {
  const auto& m = UITheme::getInstance().getMetrics();
  *out = {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          UI_10_FONT_ID,
          UI_12_FONT_ID,
          SMALL_FONT_ID,
          static_cast<int16_t>(m.topPadding),
          static_cast<int16_t>(m.headerHeight),
          static_cast<int16_t>(m.tabBarHeight),
          static_cast<int16_t>(m.verticalSpacing),
          static_cast<int16_t>(m.contentSidePadding),
          static_cast<int16_t>(m.progressBarHeight),
          0,
          0,
          0,
          0};
  return GUI.homeThemeKind();
}
