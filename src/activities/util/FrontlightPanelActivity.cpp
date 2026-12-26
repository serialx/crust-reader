#include <GfxRenderer.h>
#include <HalFrontlight.h>
#include <HalGPIO.h>
#include <Logging.h>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "components/icons/customListIcons.h"
#include "components/icons/listIcons.h"
#include "components/icons/readerToolbarIcons.h"

extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

static_assert(CrossPointSettings::SLIDE_SWITCH_FRONTLIGHT == 0 && CrossPointSettings::SLIDE_SWITCH_NIGHT_MODE == 1 &&
              CrossPointSettings::SLIDE_SWITCH_TOUCH_CONTROLS == 2);
static_assert(offsetof(decltype(CrossPointSettings::ble), enabled) == 0);

extern "C" {
bool xp_panel_toggle() { return gpio.hasToggleSwitch(); }
uint8_t xp_panel_brightness() { return Frontlight.brightness(); }
uint8_t xp_panel_warmth() { return Frontlight.warmth(); }
bool xp_panel_has_warmth() { return Frontlight.hasColorTemperature(); }
bool xp_panel_has_touch() { return mappedInputManager.hasTouch(); }
uint8_t xp_panel_orientation() { return static_cast<uint8_t>(renderer.getOrientation()); }
void xp_panel_set_warmth(uint8_t value) { Frontlight.writeWarmth(value); }
void xp_panel_promote() { renderer.promoteNextRefresh(HalDisplay::FULL_REFRESH); }
void xp_panel_log(bool entering) { LOG_DBG("ACT", "%s activity: FrontlightPanel", entering ? "Entering" : "Exiting"); }
#if !FREEINK_BAND_ONLY
extern const uint8_t* const XP_PANEL_ICONS[8] = {
    icon_sun_32_bits,         icon_sun_filled_32_bits, icon_moon_32_bits,      icon_refresh_cw_32_bits,
    icon_reader_text_24_bits, icon_pointer_32_bits,    icon_bluetooth_32_bits, icon_bluetooth_off_32_bits};
#endif
}
