#include <GfxRenderer.h>

#include <algorithm>

#include "MappedInputManager.h"
#include "ReaderSync.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

void sampleKoLayout(GfxRenderer& renderer, MappedInputManager& mappedInput, XpKoLayout& layout, int body, bool sync) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto& tokens = refreshSharedUiThemeTokens(body);
  int top = 0, right = 0, bottom = 0, left = 0;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  const auto header = sync ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                           : Rect{0, m.topPadding, renderer.getScreenWidth(), m.headerHeight};
  const auto fonts = uiScaleSpec();
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {static_cast<int16_t>(left), static_cast<int16_t>(top),
                static_cast<int16_t>(style.screen.w - left - right),
                static_cast<int16_t>(style.screen.h - top - bottom)};
  style.font = fonts.bodyFontId;
  style.min_touch = std::max(freeink::ui::DeviceContext{}.minTouchSize, tokens.minTouchSize);
  style.row_height = mappedInput.hasTouch() ? tokens.rowHeight : m.listRowHeight;
  style.row_gap = tokens.listRowGap;
  style.inset = tokens.listInset;
  style.padding = tokens.listSidePadding;
  style.radius = tokens.listRowRadius;
  style.selection = static_cast<uint8_t>(tokens.listSelectionStyle);
  style.bold = tokens.bodyText.bold;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.header = {static_cast<int16_t>(header.x), static_cast<int16_t>(header.y), static_cast<int16_t>(header.width),
                   static_cast<int16_t>(header.height)};
  layout.small_font = fonts.smallFontId;
  layout.fixed_font = UI_10_FONT_ID;
  layout.header_bottom = m.topPadding + m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.space_xs = tokens.spaceXs;
  layout.space_sm = tokens.spaceSm;
  layout.space_md = tokens.spaceMd;
  layout.space_lg = tokens.spaceLg;
  layout.touch = mappedInput.hasTouch();
}

extern GfxRenderer renderer;

// Safe area for selection, sync and XTC. Only sync requests a header.
extern "C" XpUiRect xp_reader_rect(bool header) {
  const auto rect = header ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                           : UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  return {int16_t(rect.x), int16_t(rect.y), int16_t(rect.width), int16_t(rect.height)};
}
