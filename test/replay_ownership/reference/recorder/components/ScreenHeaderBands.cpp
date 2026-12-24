#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <FreeInkUIIcon.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <Memory.h>

#include "PreparedHeader.h"
#include "UITheme.h"

namespace fui = freeink::ui;

const HeaderSample& ListBandPresentation::headerSample() {
#ifndef XP_HOME_BAND_TEST
  if (const auto* saved = savedHeader()) return *saved;
#endif
  // Font admission can repeat the capture within one update.
  if (!sampledHeader) {
    auto& sample = sampledHeader.emplace();
    sample.percentage = powerManager.getBatteryPercentage();
    sample.charging = gpio.isUsbConnected();
    if (SETTINGS.clockShowInHeader && halClock.isAvailable()) {
      halClock.formatTime(sample.clock, sizeof(sample.clock), SETTINGS.clockFormat == 1);
    }
  }
  return *sampledHeader;
}

namespace {
struct Chrome {
  GfxRenderer& renderer;
  XpUiCommand* cut;
  PreparedHeader header{};
};

// Both build full style tables. Return before the header measures or draws text.
[[gnu::noinline]] std::unique_ptr<Chrome> makeChrome(GfxRenderer& renderer, XpUiCommand* cut) {
  return makeUniqueNoThrow<Chrome>(renderer, cut);
}
[[gnu::noinline]] void setActionIcon(PreparedHeader& header, const freeink::Icon& icon) {
  header.setTrailingIcon(fui::bitmapFromIcon(icon));
}
}  // namespace

bool ListBandPresentation::screenHeader(const XpUiCommand& c, XpUiRect clip, const char* title, const char* trailing,
                                        bool back, const freeink::Icon* actionIcon, const HeaderSample* frozen,
                                        bool themeRect) {
  if (!title && GUI.homeThemeKind() == 3) return true;
  auto chrome = makeChrome(renderer, title ? homeTitle : nullptr);
  if (!chrome) return false;
  const Rect rect = themeRect ? UITheme::getInstance().getHeaderRect(renderer, true, false)
                              : Rect{c.rect.x, c.rect.y, c.rect.w, c.rect.h};
  chrome->header.capture(renderer, rect, title, trailing, back, frozen ? frozen : &headerSample());
  if (actionIcon) setActionIcon(chrome->header, *actionIcon);
  auto* owned = chrome.release();
  auto paint = [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
    const auto& chrome = *static_cast<Chrome*>(p);
    chrome.header.paint(chrome.renderer, chrome.cut);
  };
  auto release = [](void* p) { delete static_cast<Chrome*>(p); };
  return captureHeader(paint, owned, c, clip, release);
}

bool ListBandPresentation::captureHeader(Paint paint, void* owner, const XpUiCommand& c, XpUiRect clip,
                                         Release release) {
  return stamp(paint, owner, c, clip, release);
}
#endif
