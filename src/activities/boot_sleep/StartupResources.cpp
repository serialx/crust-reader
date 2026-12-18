#include <Branding.h>
#include <GfxRenderer.h>
#include <HalSystem.h>
#include <Logging.h>
#include <xp_ui_boot.h>

#include "activities/ActivityManager.h"
#include "components/UITheme.h"
#include "fontIds.h"

extern GfxRenderer renderer;

namespace {
struct StartupLeaves {
  const char *version, *product;
  const char* (*panic)();
  void (*layout)(XpUiBootLayout*);
  void (*log)(bool, bool);
  void (*wait)();
  void (*forget)(void*);
  void (*failed)();
};

void startupLayout(XpUiBootLayout* l) {
  const auto& m = UITheme::getInstance().getMetrics();
  l->screen = {0, 0, static_cast<int16_t>(renderer.getScreenWidth()), static_cast<int16_t>(renderer.getScreenHeight())};
  l->title_font = UI_10_FONT_ID;
  l->small_font = SMALL_FONT_ID;
  l->side_padding = m.contentSidePadding;
  l->top_padding = m.topPadding;
  l->header_height = m.headerHeight;
  l->spacing = m.verticalSpacing;
}
}  // namespace

// Also the emulator's breakpoint before the splash is replaced.
extern "C" void logStartupActivity(bool crash, bool entering) {
  LOG_DBG("ACT", "%s activity: %s", entering ? "Entering" : "Exiting", crash ? "Crash" : "Boot");
}

extern "C" const StartupLeaves XP_STARTUP{
    CROSSPOINT_VERSION,
    CRUST_PRODUCT_NAME,
    HalSystem::panicReason,
    startupLayout,
    logStartupActivity,
    [] { activityManager.requestUpdateAndWait(); },
    []([[maybe_unused]] void* slot) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !(defined(XP_FBF_COMPARE) && XP_FBF_COMPARE)
      renderer.forgetPresentation(static_cast<const PresentationSource*>(slot));
#endif
    },
    [] {
      assert(false && "boot screen allocation failed");
      abort();
    },
};
