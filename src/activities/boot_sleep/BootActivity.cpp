#include "BootActivity.h"

#include <Branding.h>
#include <I18n.h>

#include "components/BootSplashPresentation.h"
#if FREEINK_DEVICE_X3 && defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
#include <PreparedScreenText.h>

#include "components/SimpleScreenFonts.h"
#endif

void BootActivity::onEnter() {
  Activity::onEnter();
#if FREEINK_DEVICE_X3 && defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  if (display.usesBandPath()) {
    paintSplash();
    return;
  }
#endif
  paintBootView(XP_UI_BOOT_SPLASH, XP_UI_FAST, ViewData{tr(STR_BOOTING)});
}

#if FREEINK_DEVICE_X3 && defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
void BootActivity::paintSplash() {
  BootSplashPresentation splash(renderer, CROSSPOINT_VERSION, CRUST_PRODUCT_NAME, tr(STR_BOOTING));
  XpUiScene scene{};
  {
    PreparedScreenText text(renderer);
    SimpleScreenFonts fonts(renderer);
    const auto resources = splash.resources();
    if (!splash.prepare(scene) || !renderer.drawUiScene(scene, &resources)) {
      rejectRustScene();
      LOG_ERR("RUI", "Cannot build boot/image scene");
      return;
    }
    if (!fonts.prepareBands() || !renderer.compareUiBands(scene, &resources, text))
      LOG_ERR("FBF", "Boot splash comparison failed");
  }
  finishPaintedScene(scene, true);
}
#endif
