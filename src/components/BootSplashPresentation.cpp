#include "BootSplashPresentation.h"

#include "fontIds.h"
#include "images/Logo120.h"

// XpUiBootMetrics::width takes a mutable context pointer.
// cppcheck-suppress constParameterCallback
int32_t BootSplashPresentation::textWidth(void* context, uint32_t handle, int32_t font, uint8_t style) {
  if (handle < XP_UI_BOOT_VERSION || handle > XP_UI_BOOT_SUBTITLE) return -1;
  const auto& self = *static_cast<const BootSplashPresentation*>(context);
  return self.renderer.getTextWidth(font, self.labels[handle - XP_UI_BOOT_VERSION],
                                    static_cast<EpdFontFamily::Style>(style));
}

bool BootSplashPresentation::prepare(XpUiScene& scene) {
  XpUiBootLayout layout{};
  layout.view = XP_UI_BOOT_SPLASH;
  layout.refresh = XP_UI_FAST;
  layout.screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()),
                   static_cast<int16_t>(renderer.getScreenHeight())};
  layout.title_font = UI_10_FONT_ID;
  layout.small_font = SMALL_FONT_ID;
  layout.line_height = renderer.getLineHeight(layout.title_font);
  const XpUiBootMetrics metrics{this, textWidth};
  const XpUiBuffer arena{commands, nullptr, 5, 0};
  return xp_ui_boot_view(&layout, &metrics, &arena, &scene) != 0;
}

XpUiPaint BootSplashPresentation::resources() {
  return {this, nullptr, nullptr,
          [](void*, uint32_t id, uint32_t generation) -> uint8_t {
            return generation == 1 &&
                   (id == XP_UI_BOOT_LOGO || (id >= XP_UI_BOOT_VERSION && id <= XP_UI_BOOT_SUBTITLE));
          },
          [](void* context, const XpGlyphTarget*, const XpUiCommand* command, XpUiRect clip) {
            const auto& self = *static_cast<const BootSplashPresentation*>(context);
            if (command->resource == XP_UI_BOOT_LOGO) {
              const auto r = command->rect;
              self.renderer.drawImage(Logo120, r.x, r.y, r.w, r.h);
            } else {
              self.renderer.drawUiText(*command, clip, self.labels[command->resource - XP_UI_BOOT_VERSION]);
            }
          }};
}
