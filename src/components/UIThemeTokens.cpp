#include <xp_theme_tokens.h>

#include "UiAppHelpers.h"

extern "C" XpThemeTokens xp_native_theme_tokens(int16_t body) {
  const auto& t = refreshSharedUiThemeTokens(body);
  return {t.spaceXs,
          t.spaceSm,
          t.spaceMd,
          t.spaceLg,
          t.minTouchSize,
          t.rowHeight,
          t.listRowGap,
          t.listInset,
          t.listSidePadding,
          t.listRowRadius,
          static_cast<uint8_t>(t.listSelectionStyle),
          t.bodyText.bold,
          t.controlRadius};
}
