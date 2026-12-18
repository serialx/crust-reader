#include <GfxRenderer.h>
#include <HalFrontlight.h>
#include <Logging.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "components/icons/customListIcons.h"
#include "components/icons/listIcons.h"
#include "components/icons/readerToolbarIcons.h"
#include "util/SlideSwitch.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

namespace {
// Borrow the singleton fields only for the current input, render or exit call.
struct PanelFields {
  uint8_t *inverted, *orientation, *touch, *ble, *brightness, *warmth, *on;
  uint8_t switchLight, switchNight, switchTouch;
};
void panelFields(PanelFields* out) {
  auto& s = SETTINGS;
  out->inverted = &s.screenInverted;
  out->orientation = &s.orientation;
  out->touch = &s.touchReaderControls;
  out->ble = &s.ble.enabled;
  out->brightness = &s.frontlightBrightness;
  out->warmth = &s.frontlightWarmth;
  out->on = &s.frontlightOn;
  out->switchLight = slideSwitchOwnsLight();
  out->switchNight = slideSwitchOwns(CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE);
  out->switchTouch = slideSwitchOwns(CrossPointSettings::SLIDE_SWITCH_TOUCH_CONTROLS);
}
void promotePanelRefresh() { renderer.promoteNextRefresh(HalDisplay::FULL_REFRESH); }
struct PanelLeaves {
  void (*fields)(PanelFields*);
  uint8_t (*brightness)();
  uint8_t (*warmth)();
  bool (*hasWarmth)();
  bool (*hasTouch)();
  uint8_t (*orientation)();
  void (*setWarmth)(uint8_t);
  void (*promote)();
  void (*log)(bool);
#if !FREEINK_BAND_ONLY
  const uint8_t* icons[8];
#endif
};
}  // namespace

extern "C" const PanelLeaves XP_FRONTLIGHT_PANEL{
    panelFields,
    [] { return Frontlight.brightness(); },
    [] { return Frontlight.warmth(); },
    [] { return Frontlight.hasColorTemperature(); },
    [] { return mappedInputManager.hasTouch(); },
    [] { return static_cast<uint8_t>(renderer.getOrientation()); },
    [](uint8_t warmth) { Frontlight.writeWarmth(warmth); },
    promotePanelRefresh,
    [](bool entering) { LOG_DBG("ACT", "%s activity: FrontlightPanel", entering ? "Entering" : "Exiting"); },
#if !FREEINK_BAND_ONLY
    {icon_sun_32_bits, icon_sun_filled_32_bits, icon_moon_32_bits, icon_refresh_cw_32_bits, icon_reader_text_24_bits,
     icon_pointer_32_bits, icon_bluetooth_32_bits, icon_bluetooth_off_32_bits},
#endif
};
