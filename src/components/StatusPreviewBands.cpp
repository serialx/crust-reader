#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>

#include "StatusPreviewSample.h"
#include "UITheme.h"

extern "C" int32_t xp_native_preview_hints() { return UITheme::getInstance().getMetrics().buttonHintsHeight; }

extern "C" void xp_native_preview_sample(StatusPreviewSample* sample) {
  auto& facts = sample->facts;
  sample->layoutPercent = 0;
  if (facts.show_battery) {
    facts.battery_percent = powerManager.getBatteryPercentage();
    facts.charging = gpio.isUsbConnected();
    if (facts.show_battery_percent) sample->layoutPercent = facts.battery_percent;
  }
  facts.clock_valid = facts.clock_mode && halClock.isAvailable() &&
                      halClock.formatTime(reinterpret_cast<char*>(facts.clock), sizeof(facts.clock), facts.clock_12h);
}
#endif
