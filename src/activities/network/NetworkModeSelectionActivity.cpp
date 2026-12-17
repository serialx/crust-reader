#include "NetworkModeSelectionActivity.h"

#include <I18n.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "OpdsServerStore.h"
#include "activities/OwnedLegacyActivity.h"
#include "components/RecordingUiTarget.h"
#include "components/SleepListSource.h"
#include "components/UiAppHelpers.h"
namespace fui = freeink::ui;
namespace {
struct ModeRow {
  NetworkMode mode;
  StrId label;
  StrId desc;
  UIIcon icon;
};

constexpr ModeRow MODE_ROWS[] = {
    {NetworkMode::JOIN_NETWORK, StrId::STR_JOIN_NETWORK, StrId::STR_JOIN_DESC, UIIcon::Wifi},
    {NetworkMode::CONNECT_CALIBRE, StrId::STR_CALIBRE_WIRELESS, StrId::STR_CALIBRE_DESC, UIIcon::Library},
    {NetworkMode::CREATE_HOTSPOT, StrId::STR_CREATE_HOTSPOT, StrId::STR_HOTSPOT_DESC, UIIcon::Hotspot},
    {NetworkMode::OPDS_BROWSER, StrId::STR_OPDS_BROWSER, StrId::STR_OPDS_DESC, UIIcon::Book},
#if FREEINK_CAP_USB_MSC
    {NetworkMode::USB_DRIVE, StrId::STR_USB_DRIVE, StrId::STR_USB_DRIVE_DESC, UIIcon::Usb},
#endif
};
static_assert(sizeof(MODE_ROWS) / sizeof(MODE_ROWS[0]) == NetworkModeSelectionActivity::MAX_ITEM_COUNT);
}  // namespace
NetworkModeSelectionActivity::NetworkModeSelectionActivity(GfxRenderer& renderer, MappedInputManager& input)
    : Activity("NetworkModeSelection", renderer, input), textTarget(makeUiTarget(renderer)) {
  const bool opdsOnHome = !SETTINGS.pluginsEnabled && OPDS_STORE.hasServers();
  for (uint8_t i = 0; i < MAX_ITEM_COUNT; ++i) {
    if (opdsOnHome && MODE_ROWS[i].mode == NetworkMode::OPDS_BROWSER) continue;
    rows[rowCount++] = i;
  }
}
const char* NetworkModeSelectionActivity::text(uint32_t handle) const {
  if (handle == 0 || (handle - 1) / 4 >= rowCount) return nullptr;
  const auto& row = MODE_ROWS[rows[(handle - 1) / 4]];
  switch ((handle - 1) % 4) {
    case 0:
      return I18N.get(row.label);
    case 1:
      return I18N.get(row.desc);
    default:
      return nullptr;
  }
}
XpUiSettingsResources NetworkModeSelectionActivity::resources() {
  return {this,
          [](void* context, uint16_t index, XpUiSettingsRow* out) -> uint8_t {
            const auto& self = *static_cast<NetworkModeSelectionActivity*>(context);
            if (index >= self.rowCount) return 0;
            const auto& row = MODE_ROWS[self.rows[index]];
            *out = {I18N.get(row.label), I18N.get(row.desc), nullptr, static_cast<uint32_t>(index + 1), 0, 0, 1, 0};
            return 1;
          },
          [](void* context, const char* value, int32_t font, uint8_t bold) -> int32_t {
            return static_cast<NetworkModeSelectionActivity*>(context)->renderer.getTextWidth(
                font, value, static_cast<EpdFontFamily::Style>(bold));
          },
          [](void* context, const char* value, int32_t font, uint8_t bold, uint8_t lines, int16_t width) -> int32_t {
            auto& self = *static_cast<NetworkModeSelectionActivity*>(context);
            self.textTarget.setFont(0, font);
            fui::TextStyle style;
            style.font = 0;
            style.bold = bold;
            style.maxLines = lines;
            return fui::measureWrappedText(self.textTarget, value, style, width).height;
          },
          [](void* context, int32_t font) -> int32_t {
            return static_cast<NetworkModeSelectionActivity*>(context)->renderer.getLineHeight(font);
          },
          rowCount,
          0};
}
void NetworkModeSelectionActivity::physicalLayout(XpUiSettingsLayout& layout) {
  const auto& m = UITheme::getInstance().getMetrics();
  const auto fonts = uiScaleSpec();
  const auto device = textTarget.deviceContext();
  const auto safe = device.safeRect();
  layout = {};
  layout.list.screen = {0, 0, device.width, device.height};
  layout.list.area = {safe.x, safe.y, safe.width, safe.height};
  layout.list.font = fonts.bodyFontId;
  layout.list.row_height = mappedInput.hasTouch() ? 0 : m.listRowHeight;
  layout.list.row_gap = m.listRowGap;
  layout.list.inset = m.listInset;
  layout.list.padding = m.listSidePadding;
  layout.list.scroll_width = m.listScrollWidth;
  layout.list.radius = m.listRowRadius;
  layout.list.selection = m.listSelectionStyle;
  layout.list.scroll_left = m.listScrollSide;
  layout.list.bold = m.listTitleBold;
  layout.small_font = fonts.smallFontId;
  layout.top_padding = m.topPadding;
  layout.header_height = m.headerHeight;
  layout.hints_height = m.buttonHintsHeight;
  layout.spacing = m.verticalSpacing;
  layout.touch = mappedInput.hasTouch();
}

void NetworkModeSelectionActivity::paint(const XpUiCommand& command, XpUiRect clip) {
  const auto r = command.rect;
  if (command.resource == XP_UI_NETWORK_HEADER) {
    GUI.drawHeader(renderer, Rect{r.x, r.y, r.w, r.h}, tr(STR_FILE_TRANSFER));
  } else if (command.resource == XP_UI_NETWORK_FOOTER) {
    const auto labels = mappedInput.mapLabels(tr(STR_BACK), tr(STR_SELECT), tr(STR_DIR_UP), tr(STR_DIR_DOWN));
    GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
  } else if (command.kind == XP_UI_BITMAP) {
    const auto old = renderer.getClipRect();
    renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    RecordingUiTarget recording(textTarget, renderer);
    fui::DrawTarget& target =
        renderer.recordingPlan() ? static_cast<fui::DrawTarget&>(recording) : static_cast<fui::DrawTarget&>(textTarget);
#else
    auto& target = textTarget;
#endif
    target.bitmap({r.x, r.y, r.w, r.h}, listIconFor(MODE_ROWS[rows[(command.resource - 1) / 4]].icon, 32),
                  fui::BitmapMode::Contain,
                  fui::Paint::solid(command.paint == 1 ? fui::Color::White : fui::Color::Black), fui::Rotation::None);
    renderer.setClipRect(old[0], old[1], old[2], old[3]);
  } else
    renderer.drawUiText(command, clip, text(command.resource));
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool NetworkModeSelectionActivity::describeSleepRow(const XpUiCommand& command, SleepListLeaf& leaf) const {
  if (command.kind != XP_UI_BITMAP) {
    leaf.labels[0] = text(command.resource);
    return leaf.labels[0] != nullptr;
  }
  const unsigned row = (command.resource - 1) / 4;
  if (row >= rowCount || command.resource % 4 != 0) return false;
  leaf.kind = SleepListLeaf::Kind::Icon;
  leaf.icon = listIconFor(MODE_ROWS[rows[row]].icon, 32);
  return true;
}
#endif

void NetworkModeSelectionActivity::prepareResult(bool cancelled, uint8_t mode) {
  if (cancelled) {
    ActivityResult result;
    result.isCancelled = true;
    setResult(std::move(result));
  } else {
    setResult(NetworkModeResult{MODE_ROWS[rows[mode]].mode});
  }
}

namespace {
NetworkModeSelectionActivity& modes(const void* object) {
  return *static_cast<NetworkModeSelectionActivity*>(nativeActivity(object));
}
}  // namespace
const XpNetworkModesPhysical XP_NETWORK_MODES_PHYSICAL = {
    [](void* object, XpUiSettingsLayout* out) { modes(object).physicalLayout(*out); },
    [](void* object) { return modes(object).resources(); },
    [](void* object, const XpUiCommand* command, XpUiRect clip) { modes(object).paint(*command, clip); },
    [](int32_t delta, uint16_t count) {
      LOG_DBG("LIST", "%s swipe delta=%d count=%d", "NetworkModeSelection", static_cast<int>(delta), count);
    },
    [](uint8_t invalid) {
      if (invalid)
        LOG_ERR("RUI", "Invalid scene in %s", "NetworkModeSelection");
      else
        LOG_ERR("RUI", "Cannot build scene in %s", "NetworkModeSelection");
    },
    [](void* object, uint8_t cancelled, uint8_t mode) { modes(object).prepareResult(cancelled != 0, mode); }};

#if defined(CONFIG_IDF_TARGET_ESP32C3)
static_assert(sizeof(NetworkModeSelectionActivity) <= 224);
#endif
