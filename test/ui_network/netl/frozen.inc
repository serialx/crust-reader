// 6b9f9ae11 CatalogPhysical.cpp and WifiSelectionPhysical.cpp, with table entries named.
[[gnu::noinline]] uint8_t fillLayout(XpUiCatalogLayout* out, uint8_t kind, uint8_t notice) {
  auto target = makeUiTarget(renderer);
  auto& layout = *out;
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  const auto device = target.deviceContext();
  const auto safe = UITheme::getInstance().getScreenSafeArea(renderer, true, false);
  layout = {};
  auto& style = layout.list;
  style.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                  static_cast<int16_t>(renderer.getScreenHeight())};
  style.area = {device.safeArea.left, device.safeArea.top,
                static_cast<int16_t>(device.width - device.safeArea.left - device.safeArea.right),
                static_cast<int16_t>(device.height - device.safeArea.top - device.safeArea.bottom)};
  style.font = fonts.bodyFontId;
  layout.safe = {static_cast<int16_t>(safe.x), static_cast<int16_t>(safe.y), static_cast<int16_t>(safe.width),
                 static_cast<int16_t>(safe.height)};
  layout.small_font = fonts.smallFontId;
  layout.title_font = fonts.titleFontId;
  if (kind == XP_UI_CATALOG_BROWSER && notice) {
#ifdef OMIT_FONTS
    layout.notice_font = NOTOSANS_14_FONT_ID;
#else
    layout.notice_font = NOTOSANS_12_FONT_ID;
#endif
  }
  layout.hints_height = m.buttonHintsHeight;
  layout.touch = mappedInputManager.hasTouch();
  return GUI.homeThemeKind();
}

struct WifiPhysical { static void screenFacts(void*, XpUiWifiLayout*); };
void WifiPhysical::screenFacts(void*, XpUiWifiLayout* out) {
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
  b.touch = mappedInputManager.hasTouch();
  b.fixed_font = UI_10_FONT_ID;
  b.help_font = SMALL_FONT_ID;
  layout.legacy_body_font = UI_12_FONT_ID;
  layout.language = static_cast<uint8_t>(I18N.getLanguage());
  layout.theme = GUI.homeThemeKind();
  *out = layout;
}

auto tokens = [](XpUiCatalogLayout* layout, int16_t bodyLine) {
      const auto& tokens = refreshSharedUiThemeTokens(bodyLine);
      layout->space_md = tokens.spaceMd;
      layout->button_height = tokens.rowHeight;
      layout->control_radius = tokens.controlRadius;
    };
auto offset = []() -> int16_t { return BoardConfig::ACTIVE.headerOffsetY; };
