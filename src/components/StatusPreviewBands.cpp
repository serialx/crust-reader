#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <I18n.h>

#include "StatusLayout.h"
#include "StatusPreviewSample.h"

extern GfxRenderer renderer;

// Place the caption and the preview of the status bar. Rust records them and calls
// xp_native_preview_sample after the installation, before the first band is transferred.
extern "C" void xp_native_preview_layout(StatusPreviewSample* sample) {
  constexpr int captionPadding = 40;
  const int hints = UITheme::getInstance().getMetrics().buttonHintsHeight;
  sample->captionX = (renderer.getScreenWidth() - renderer.getTextWidth(UI_10_FONT_ID, tr(STR_PREVIEW))) / 2;
  sample->captionY = renderer.getScreenHeight() - UITheme::getInstance().getStatusBarHeight() - hints - captionPadding;
  captureStatusLayout(renderer, &sample->facts, nullptr);
  sample->facts.screen_height -= hints;
}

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
