#include <xp_settings_shell.h>

#include "activities/ActivityManager.h"
#include "activities/reader/RustReaderDrawing.h"
#include "components/UITheme.h"
#include "components/UiAppHelpers.h"
#include "fontIds.h"

void xp_settings_shell_metrics(XpUiUtilityFacts* facts, XpUiSettingsLayout* layout) {
  const auto& renderer = activityManager.renderer;
  sampleUtilityFacts(renderer, activityManager.mappedInput, *facts);
  const auto& m = UITheme::getInstance().getMetrics();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  *layout = {};
  layout->list.row_height = m.listRowHeight;
  layout->list.row_gap = m.listRowGap;
  layout->list.inset = m.listInset;
  layout->list.padding = m.listSidePadding;
  layout->list.scroll_width = m.listScrollWidth;
  layout->list.scroll_left = m.listScrollSide;
  layout->safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                  static_cast<int16_t>(safe.height)};
  layout->fixed_font = UI_12_FONT_ID;
  layout->help_font = UI_10_FONT_ID;
  layout->tab_height = m.tabBarHeight;
  layout->preview_height = UITheme::getInstance().getStatusBarHeight();
  layout->side_padding = m.contentSidePadding;
}

void xp_settings_shell_paint(const XpUiCommand* command, const char* title) {
  const auto r = command->rect;
  GUI.drawHeader(activityManager.renderer, Rect{r.x, r.y, r.w, r.h}, title, CROSSPOINT_VERSION);
}

void xp_settings_shell_theme_reload(bool change) {
  if (change) {
    UITheme::getInstance().changeTheme(static_cast<CrossPointSettings::UI_THEME>(SETTINGS.uiTheme));
  } else {
    UITheme::getInstance().reload();
  }
}
