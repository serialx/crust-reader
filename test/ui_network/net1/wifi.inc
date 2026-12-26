// d490e7a90, src/activities/network/WifiSelectionPhysical.cpp
void WifiPhysical::screenFacts(void*, XpUiWifiLayout* out) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  freeink::ui::DeviceContext device;
  device.width = renderer.getScreenWidth();
  device.height = renderer.getScreenHeight();
  int top, right, bottom, left;
  renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
  device.safeArea = {static_cast<int16_t>(top), static_cast<int16_t>(right), static_cast<int16_t>(bottom),
                     static_cast<int16_t>(left)};
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  XpUiWifiLayout layout{};
  auto& b = layout.base;
  b.list.screen = {0, 0, device.width, device.height};
  b.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
            static_cast<int16_t>(safe.height)};
  const auto deviceSafe = device.safeRect();
  b.list.area = {deviceSafe.x, deviceSafe.y, deviceSafe.width, deviceSafe.height};
  b.list.font = fonts.bodyFontId;
  b.small_font = fonts.smallFontId;
  b.list.row_height = m.listRowHeight;
  b.list.row_gap = m.listRowGap;
  b.list.inset = m.listInset;
  b.list.padding = m.listSidePadding;
  b.list.scroll_width = m.listScrollWidth;
  b.list.radius = m.listRowRadius;
  b.list.selection = m.listSelectionStyle;
  b.list.scroll_left = m.listScrollSide;
  b.list.bold = m.listTitleBold;
  b.top_padding = m.topPadding;
  b.header_height = m.headerHeight;
  b.tab_height = m.tabBarHeight;
  b.spacing = m.verticalSpacing;
  b.side_padding = m.contentSidePadding;
  b.touch = mappedInputManager.hasTouch();
  b.fixed_font = UI_10_FONT_ID;
  b.help_font = SMALL_FONT_ID;
  layout.legacy_body_font = UI_12_FONT_ID;
  layout.popup_border = m.popupFrameThickness;
  layout.popup_radius = m.popupCornerRadius;
  layout.language = static_cast<uint8_t>(I18N.getLanguage());
  layout.theme = GUI.homeThemeKind();
  *out = layout;
}
