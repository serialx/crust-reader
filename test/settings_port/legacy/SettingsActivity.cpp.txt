#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <I18n.h>
#include <Logging.h>
#include <WiFi.h>
#include <xp_section.h>

#include <algorithm>
#include <cstdio>
#include <iterator>

#include "CrossPointSettings.h"
#include "MappedInputManager.h"
#include "SdCardFontSystem.h"
#include "SilentRestart.h"
#include "components/OptionPopup.h"
#include "components/UITheme.h"
#include "fontIds.h"
#include "util/HomeButtonInput.h"
#include "util/PluginEvents.h"
#include "util/PluginLocations.h"

namespace {
void facts(XpSectionFacts* out) {
  static_assert(static_cast<unsigned>(HomeButtonAction::Count) == 13);
  static_assert(CrossPointSettings::MIN_SLEEP_TIMEOUT_MINUTES == 1 &&
                CrossPointSettings::MAX_SLEEP_TIMEOUT_MINUTES == 31);
  static_assert(CrossPointSettings::SLEEP_SCREEN_MODE::QUICK_RESUME == 6);
  *out = {{SMALL_FONT_ID, UI_10_FONT_ID, UI_12_FONT_ID},
          gpio.hasEdgeSideButtons(),
          {MappedInputManager::frontButtonsInPhysicalOrder(), static_cast<uint8_t>(I18N.getLanguage()),
           GUI.homeThemeKind(), static_cast<int16_t>(UITheme::getInstance().getMetrics().contentSidePadding)}};
#if FREEINK_DEVICE_EEGO_A4
  const StrId texts[] = {StrId::STR_EEGO_A4_CALIBRATE_DISPLAY, StrId::STR_EEGO_A4_CALIBRATE_DISPLAY_PROMPT,
                         StrId::STR_EEGO_A4_CALIBRATING_DISPLAY};
  std::transform(std::begin(texts), std::end(texts), out->calibration,
                 [](StrId id) { return static_cast<uint16_t>(id); });
#endif
}
}  // namespace

void xp_settings_languages(XpLanguages* out) {
  *out = {SORTED_LANGUAGE_INDICES, static_cast<uint8_t>(std::size(SORTED_LANGUAGE_INDICES)),
          static_cast<uint8_t>(I18N.getLanguage())};
}

void xp_settings_apply_language(uint8_t value) { I18N.applySelectedLanguage(static_cast<Language>(value)); }

const XpSectionPhysical XP_SECTION_PHYSICAL{
    facts,
    [](char* out, const char* format, unsigned value) { snprintf(out, 32, format, value); },
    [] { return sdFontSystem.activeUiFontName(); },
    [](const char* name, bool ok, bool vector) { sdFontSystem.uiFontBound(name, ok, vector); },
    [] {
      if (WiFi.getMode() == WIFI_MODE_NULL) return false;
      WiFi.disconnect(false);
      return true;
    },
    prepareSilentRestartToSettings,
    finishSilentRestart,
    [] {
#if FREEINK_DEVICE_EEGO_A4
      const auto median = display.calibrateVcom();
      if (median)
        LOG_INF("SET", "Display calibration saved: VCOM 0x%02X", static_cast<unsigned>(median));
      else
        LOG_ERR("SET", "Display calibration failed; previous setting kept. On early failure, check panel response.");
      return median != 0;
#else
      return false;
#endif
    },
    [](void* popup, unsigned i) { return static_cast<OptionPopup*>(popup)->optionLabel(i); },
    [] {
#if FREEINK_DEVICE_EEGO_A4
      extern GfxRenderer renderer;
      renderer.clearScreen();
#endif
    },
    PluginLocations::beginScan,
    PluginLocations::finishScan,
    PluginLocations::samplePlugin,
    PluginLocations::keepPlugin,
    pluginevents::prepareSubscriptions,
    pluginevents::releaseSubscriptions};
