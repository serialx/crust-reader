#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <Memory.h>
#include <xp_app.h>

#include "CrossPointSettings.h"
#include "components/PopupPresentation.h"
#include "components/SleepListSource.h"
#include "components/UITheme.h"
extern GfxRenderer renderer;
extern MappedInputManager mappedInputManager;

bool ListBandPresentation::footer(const XpUiCommand& command, XpUiRect clip, MappedInputManager::Labels labels) {
  struct Footer {
    GfxRenderer& renderer;
    const BaseTheme& theme;
    MappedInputManager::Labels labels;
  };
  auto paint = [](void* p, const XpGlyphTarget*, const XpUiCommand*, XpUiRect) {
    auto& f = *static_cast<Footer*>(p);
    f.theme.drawButtonHints(f.renderer, f.labels.btn1, f.labels.btn2, f.labels.btn3, f.labels.btn4);
  };
  Footer footer{renderer, GUI, labels};
  return stamp(paint, &footer, command, clip);
}

extern "C" void xp_app_column_damage(void* history, uint8_t screen, const XpUiPlan* plan, uint32_t seed,
                                     XpDisplayHomeWindow* window);

void ListBandPresentation::setWindow(WindowScreen screen, void* history, const XpUiPlan* plan, uint32_t underlay) {
  const uint32_t seed = 2166136261u ^ underlay ^ static_cast<uint32_t>(wireInverted != invert);
  homeSource.window = {};
  xp_app_column_damage(history, static_cast<uint8_t>(screen), plan, seed, &homeSource.window);
  if (homeSource.window.current) homeSource.source.struct_size = sizeof(homeSource);
}

bool ListBandPresentation::listWindow(WindowScreen screen, void* history) {
  if (target.orientation != GfxRenderer::Portrait ||
      (display.getController() != HalDisplay::Controller::UC8253 && !BoardConfig::usesUc8279dBandPath()))
    return true;
  if (BoardConfig::usesUc8279dBandPath() && !listPlan) return true;
  if (recording) recording->listWindows = true;
  if (screen == WindowScreen::PopupUnderlay) {
    setWindow(screen, nullptr, nullptr);
    return true;
  }
  if (popupCount > 1 || (popupCount && !popupPlans)) return true;

  uint32_t underlay = 0;
  if (raster) {
    // UC8279d records the toolbar and its dialog separately above the borrowed page.
    if (screen != WindowScreen::Toolbar || !listPlan) return true;
    if (hasActionUnderlay) {
      const auto& actions = *static_cast<const ListBandPresentation*>(rasterOwner);
      if (!actions.popupPlans) return true;
      for (unsigned i = 0; i < actions.popupCount; ++i)
        underlay = xp_ui_plan_signature(actions.popupPlans[i].get(), underlay);
    }
    if (popupCount) underlay = xp_ui_plan_signature(listPlan.get(), underlay);
  } else if (popupCount) {
    // Replay verified the list below the popup.
    if (!original || checkedPopups != 0) return true;
    underlay = original->pixelDigest;
  }
  setWindow(screen, history, popupCount ? popupPlans[0].get() : listPlan.get(), underlay);
  return true;
}
#endif
