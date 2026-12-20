#include <BoardConfig.h>
#if FREEINK_CAP_USB_MSC
#include <HalStorage.h>
#include <I18n.h>
#include <xp_ui_network.h>

#include "MappedInputManager.h"
#include "SilentRestart.h"
#include "components/UiAppHelpers.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;
namespace fui = freeink::ui;
static_assert(sizeof(XpUiNetworkLayout) == 32 && alignof(XpUiNetworkLayout) == 4);
static_assert(offsetof(XpUiNetworkLayout, small_font) == 16 && offsetof(XpUiNetworkLayout, reserved) == 30);
static_assert(static_cast<uint8_t>(UsbDriveState::Unsupported) == XP_UI_USB_UNSUPPORTED);
static_assert(static_cast<uint8_t>(UsbDriveState::WaitingForHost) == XP_UI_USB_WAITING);
static_assert(static_cast<uint8_t>(UsbDriveState::Connected) == XP_UI_USB_CONNECTED);
static_assert(static_cast<uint8_t>(UsbDriveState::Ejected) == XP_UI_USB_EJECTED);
static_assert(static_cast<uint8_t>(UsbDriveState::Disconnected) == XP_UI_USB_DISCONNECTED);
static_assert(static_cast<uint8_t>(UsbDriveState::IoError) == XP_UI_USB_IO_ERROR);

static const char* usbText(const uint32_t handle) {
  switch (handle) {
    case XP_UI_USB_PREPARING_TEXT:
      return tr(STR_USB_DRIVE_PREPARING);
    case XP_UI_USB_EJECT_TEXT:
      return tr(STR_USB_DRIVE_EJECT_HINT);
    case XP_UI_USB_WAITING_TEXT:
      return tr(STR_USB_DRIVE_WAITING);
    case XP_UI_USB_CONNECTED_TEXT:
      return tr(STR_USB_DRIVE_CONNECTED);
    case XP_UI_USB_DELAY_TEXT:
      return tr(STR_USB_DRIVE_CONNECT_DELAY);
    case XP_UI_USB_START_ERROR_TEXT:
      return tr(STR_USB_DRIVE_START_ERROR);
    case XP_UI_USB_ERROR_TEXT:
      return tr(STR_USB_DRIVE_ERROR);
    default:
      return nullptr;
  }
}

extern "C" {
bool xp_usb_begin() { return Storage.beginUsbDrive(); }
void xp_usb_end() { Storage.endUsbDrive(); }
uint8_t xp_usb_state() { return static_cast<uint8_t>(Storage.usbDriveState()); }
bool xp_usb_suspended() { return Storage.usbDriveHostSuspended(); }
bool xp_usb_disconnect() { return Storage.disconnectUsbDriveHost(); }
void xp_usb_restart() {
  if (mappedInputManager.wasPressed(MappedInputManager::Button::Power)) mappedInputManager.setPowerSuppressed(true);
  restartToHomeAfterStorageHandoff();
}
void xp_usb_layout(XpUiNetworkLayout* out) {
  const auto& m = UITheme::getInstance().getMetrics();
  auto target = makeUiTarget(renderer);
  const auto& theme = refreshSharedUiThemeTokens(target);
  const auto safe = target.deviceContext().safeRect();
  *out = {{0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())},
          {safe.x, safe.y, safe.width, safe.height},
          uiScaleSpec().smallFontId,
          static_cast<int16_t>(m.topPadding),
          static_cast<int16_t>(m.headerHeight),
          static_cast<int16_t>(m.buttonHintsHeight),
          static_cast<int16_t>(m.contentSidePadding),
          theme.spaceMd,
          0};
}
int16_t xp_usb_height(void*, uint32_t handle, int32_t, int16_t width, uint8_t bold, uint8_t lines) {
  const auto target = makeUiTarget(renderer);
  fui::TextStyle style;
  style.font = fui::GfxRendererTarget::FONT_SMALL;
  style.align = fui::TextAlign::Center;
  style.bold = bold;
  style.maxLines = lines;
  return fui::measureWrappedText(target, usbText(handle), style, width).height;
}
void xp_usb_draw(void*, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
  const auto previous = renderer.getClipRect();
  renderer.setClipRect(clip.x, clip.y, clip.w, clip.h);
  const auto& r = command->rect;
  if (command->kind == XP_UI_TEXT_HANDLE) {
    renderer.drawUiText(*command, clip, usbText(command->resource));
  } else if (command->resource == XP_UI_NETWORK_HEADER) {
    GUI.drawHeader(renderer, Rect{r.x, r.y, r.w, r.h}, tr(STR_USB_DRIVE));
  } else if (command->resource == XP_UI_NETWORK_FOOTER) {
    const auto labels = mappedInputManager.mapLabels(tr(STR_BACK), "", "", "");
    GUI.drawButtonHints(renderer, labels.btn1, labels.btn2, labels.btn3, labels.btn4);
  }
  renderer.setClipRect(previous[0], previous[1], previous[2], previous[3]);
}
}
#endif
