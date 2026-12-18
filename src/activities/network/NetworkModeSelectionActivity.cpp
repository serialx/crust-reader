#include "NetworkModeSelectionActivity.h"

#include <I18n.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "OpdsServerStore.h"
#include "activities/OwnedLegacyActivity.h"
#include "components/SleepListSource.h"
#include "components/UiAppHelpers.h"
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
XpNetworkModeRows NetworkModeSelectionActivity::visibleRows() const {
  XpNetworkModeRows out{};
  static_assert(MAX_ITEM_COUNT <= sizeof(out.keys) / sizeof(out.keys[0]));
  out.count = rowCount;
  for (uint8_t i = 0; i < rowCount; ++i) {
    const auto& row = MODE_ROWS[rows[i]];
    out.keys[i][0] = static_cast<uint16_t>(row.label);
    out.keys[i][1] = static_cast<uint16_t>(row.desc);
    out.icons[i] = listIconFor(row.icon, 32).data;
  }
  return out;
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

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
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
    [](void* object) { return modes(object).visibleRows(); },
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
