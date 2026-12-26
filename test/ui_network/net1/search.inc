// d490e7a90, src/activities/CatalogPhysical.cpp
// CatalogUiActivity::searchButtonRect. BaseTheme::applyHeaderStatus sets the
// trailing size and action offset; only the title capital's optical drop
// needs the font, and Rust measures it.
[[gnu::noinline]] XpUiRect searchButtonRect(int16_t opticalDrop, int16_t bodyLine) {
  const int16_t minimum = refreshSharedUiThemeTokens(bodyLine).minTouchSize;
  constexpr int16_t headerButtonSize = 48;
  fui::HeaderProps header;
  const auto& m = UITheme::getInstance().getMetrics();
  const int16_t bandHeight = static_cast<int16_t>(m.headerHeight);
  const int16_t contentStrip = static_cast<int16_t>(m.batteryBarHeight);
  const int shift = BaseTheme::HEADER_STATUS_TOP - m.topPadding;
  const auto actionOffsetY =
      static_cast<int16_t>(contentStrip + (bandHeight - contentStrip - headerButtonSize) / 2 - 4 + opticalDrop - shift);
  const int16_t width = renderer.getScreenWidth(), height = renderer.getScreenHeight();
  const auto band = BaseTheme::headerBand(
      renderer, {0, static_cast<int16_t>(m.topPadding), width, static_cast<int16_t>(m.headerHeight)}, header);
  const auto rect =
      fui::ensureMinTouchRect({static_cast<int16_t>(band.right() - 12 - headerButtonSize),
                               static_cast<int16_t>(band.y + 4 + actionOffsetY), headerButtonSize, headerButtonSize},
                              minimum, {0, 0, width, height});
  return {rect.x, rect.y, rect.width, rect.height};
}
