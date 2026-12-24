// PaintData in xp-ui/src/network/wifi_physical.rs. FlowText lends labels[1] and labels[2] as line buffers.
struct XpWifiPaintData {
  const char* labels[4];
  uint8_t kind;
};
constexpr uint8_t XP_WIFI_DRAW_FLOW_TEXT = 2;
extern "C" void xp_app_test_wifi_flow(const XpAppResources*, const XpUiCommand*, XpUiRect, const XpWifiPaintData*);
static GfxRenderer* flowRenderer;
static void rustFlow(GfxRenderer& renderer, const XpUiCommand& c, XpUiRect clip, const networkui::Resource& resource) {
  flowRenderer = &renderer;
  XpAppResources services{};
  services.text_width = [](XpAppText text, int32_t font, uint8_t bold) -> int32_t {
    char buffer[64]{};
    assert(text.len < sizeof(buffer));
    if (text.len) memcpy(buffer, text.data, text.len);
    return flowRenderer->getTextWidth(font, buffer, static_cast<EpdFontFamily::Style>(bold));
  };
  services.line_height = [](int32_t font) -> int32_t { return flowRenderer->getLineHeight(font); };
  services.text_draw = [](const XpUiCommand* line, XpUiRect bounds, XpAppText label) {
    assert(label.data[label.len] == 0);
    flowRenderer->drawUiText(*line, bounds, reinterpret_cast<const char*>(label.data));
  };
  const XpWifiPaintData data{{resource.labels[0], resource.labels[1], resource.labels[2]}, XP_WIFI_DRAW_FLOW_TEXT};
  xp_app_test_wifi_flow(&services, &c, clip, &data);
}
