struct DefinitionBand {
  fui::HeaderProps props{};
  fui::Rect band{};
  fui::BatteryIndicatorProps icon{};
  std::unique_ptr<uint8_t[]> plain;
  std::unique_ptr<char[]> headword;
  char counter[16]{};
};

extern "C" bool xp_native_definition_band_prepare(DefinitionBand* frame, const XpDefinitionPayloadStorage* storage,
                                                  XpUiRect rect, int32_t page, int32_t pages,
                                                  DefinitionBandHeader* style) {
  const auto& slot = DefinitionPayload::get(storage).slots[0];
  auto& props = frame->props;
  if (pages > 1) snprintf(frame->counter, sizeof(frame->counter), "%d/%d", int(page + 1), int(pages));
  fui::GfxRendererTarget target(renderer);
  target.setFont(fui::GfxRendererTarget::FONT_BODY, uiScaleSpec().bodyFontId);
  const HeaderSample synthetic{};
  frame->band = BaseTheme::prepareHeader(renderer, Rect{rect.x, rect.y, rect.w, rect.h}, slot.headword.c_str(),
                                         pages > 1 ? frame->counter : nullptr, true, target, props, &synthetic);
  const auto& status = props.status;
  const auto& band = frame->band;
  const int line = renderer.getLineHeight(uiScaleSpec().titleFontId);
  // A shared title row can truncate at different widths for different sensor values.
  if ((band.height - line) / 2 + props.titleOffsetY < status.stripHeight) return false;
  const bool clock =
      UITheme::getInstance().getMetrics().headerShowsClock && SETTINGS.clockShowInHeader && halClock.isAvailable();
  *style = {{band.x, band.y, band.width, band.height},
            status.edgeInset,
            status.stripHeight,
            status.battery.glyphWidth,
            status.battery.glyphHeight,
            status.battery.gap,
            status.batteryLeft,
            status.clockCentered,
            status.battery.label != nullptr,
            clock,
            SETTINGS.clockFormat == 1,
            SMALL_FONT_ID};
  frame->icon = status.battery;
  frame->icon.label = nullptr;
  props.status.showBattery = false;
  props.status.clockText = nullptr;
  return true;
}

extern "C" void xp_native_definition_band_title(const DefinitionBand* frame) {
  const auto fonts = uiScaleSpec();
  PreparedGfxTarget target(renderer, SMALL_FONT_ID, fonts.bodyFontId, fonts.titleFontId, SMALL_FONT_ID);
  // prepareHeader() fills the same properties as for a list header. The band has no hit rects.
  header_paint::paint(target.targetForPass(), frame->band, frame->props);
}

extern "C" void xp_native_definition_band_battery(const DefinitionBand* frame, int16_t x, uint16_t percent,
                                                  bool charging) {
  auto icon = frame->icon;
  icon.percent = static_cast<uint8_t>(std::min<uint16_t>(100, percent));
  icon.charging = charging;
  fui::GfxRendererFrame<1> ui(renderer);
  fui::batteryIndicator(
      ui.frame, {x, frame->band.y, static_cast<int16_t>(icon.glyphWidth + 2), frame->props.status.stripHeight}, icon);
}
