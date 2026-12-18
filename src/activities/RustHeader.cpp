#include <BoardConfig.h>

#if !FREEINK_BAND_ONLY
#include <GfxRenderer.h>
#include <HalClock.h>
#include <HalGPIO.h>
#include <HalPowerManager.h>
#include <xp_app_header.h>

#include "CrossPointSettings.h"
#include "components/HeaderBackTapTarget.h"
#include "components/UIScale.h"
#include "components/UITheme.h"
#include "components/icons/headerIcons.h"

const XpHeaderServices XP_HEADER_SERVICES{
    .facts =
        [](void* raw, XpHeaderFacts* out, XpUiRect* list) {
          const auto& renderer = *static_cast<GfxRenderer*>(raw);
          auto& theme = UITheme::getInstance();
          if (list) {
            const auto r = theme.getHeaderRect(renderer, true, false);
            *list = {static_cast<int16_t>(r.x), static_cast<int16_t>(r.y), static_cast<int16_t>(r.width),
                     static_cast<int16_t>(r.height)};
          }
          int top, right, bottom, left;
          renderer.getOrientedViewableTRBL(&top, &right, &bottom, &left);
          const auto& m = theme.getMetrics();
          out->title_font = uiScaleSpec().titleFontId;
          out->label_font = SMALL_FONT_ID;
          out->left = left;
          out->right = right;
          out->corner = BoardConfig::ACTIVE.cornerRadius;
          out->offset = BoardConfig::ACTIVE.headerOffsetY;
          out->top = m.topPadding;
          out->height = m.headerHeight;
          out->content_strip = m.batteryBarHeight;
          out->padding = m.headerSidePadding;
          out->align = m.headerTitleAlign;
          out->underline = m.headerUnderlineSize;
          out->show_percent =
              SETTINGS.hideBatteryPercentage != CrossPointSettings::HIDE_BATTERY_PERCENTAGE::HIDE_ALWAYS;
          out->twelve = SETTINGS.clockFormat == 1;
          out->back = gpio.hasTouch() ? icon_header_back_32_bits : nullptr;
        },
    .battery = [](XpHalBatteryServices* services,
                  bool* gauge) { return powerManager.batteryContext(*services, *gauge); },
    .charging = [] { return gpio.isUsbConnected(); },
    .clock = [](XpHalClockServices* services) -> XpHalClock* {
      return SETTINGS.clockShowInHeader && halClock.isAvailable() ? halClock.readContext(*services) : nullptr;
    },
    .local =
        [](int64_t utc, uint8_t* hour, uint8_t* minute) {
          const auto value = static_cast<time_t>(utc);
          struct tm local;
          localtime_r(&value, &local);
          *hour = local.tm_hour;
          *minute = local.tm_min;
        },
    .hit =
        [](XpUiRect r) {
          if (r.w) {
            HeaderBackTapTarget::set(r.x, r.y, r.w, r.h);
          } else {
            HeaderBackTapTarget::clear();
          }
        },
};
#endif
