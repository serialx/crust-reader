#include "BootSplashPresentation.h"

#include "Branding.h"
#include "fontIds.h"
#include "images/Logo120.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <I18n.h>
#include <Memory.h>

#include "ListBandPresentation.h"
#endif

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

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
bool BootSplashPresentation::prepareRows(GfxRenderer& renderer, DetachedRows& rows) {
  BootSplashPresentation splash(renderer, CROSSPOINT_VERSION, CRUST_PRODUCT_NAME, tr(STR_BOOTING));
  XpUiScene scene{};
  if (!splash.prepare(scene)) return false;
  auto frame = makeUniqueNoThrow<ListBandPresentation>(renderer, scene);
  if (!frame) return false;
  const auto freeze = [](void* raw, ListBandPresentation& target, const XpUiCommand& command, XpUiRect clip) {
    auto& splash = *static_cast<BootSplashPresentation*>(raw);
    if (command.resource == XP_UI_BOOT_LOGO) return target.stamp(splash.resources().resource, raw, command, clip);
    return target.text(command, clip, splash.labels[command.resource - XP_UI_BOOT_VERSION]);
  };
  return frame->prepare(splash.resources(), freeze, true) &&
         ListBandPresentation::deliver(std::move(frame), nullptr, nullptr, &rows);
}

bool BootSplashPresentation::replay(void* owner, PresentationSource::Use use, void* context, DetachedRows* detached,
                                    bool) {
  auto& renderer = *static_cast<GfxRenderer*>(owner);
  DetachedRows rows;
  const auto orientation = renderer.getOrientation();
  renderer.setOrientation(GfxRenderer::Portrait);
  const bool ready = prepareRows(renderer, rows);
  renderer.setOrientation(orientation);
  if (ready) PresentationSource::deliver(rows, use, context, detached);
  return ready;
}
#endif
