#include "PopupPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <GfxRenderer.h>
#include <xp_app.h>

extern GfxRenderer renderer;

extern "C" bool xp_screen_redraw(const PresentationSource* shown);  // app/scene/shown.rs

bool restorePopupUnderlay(GfxRenderer&, const PresentationSource* origin) { return origin && xp_screen_redraw(origin); }

extern "C" bool xp_native_restore_navigation(XpSplashReplay expectedSplash) {
  const auto* origin = renderer.navigationOrigin();
  if (!origin) {
    origin = renderer.presentationSource();
    if (!renderer.isDirectPresentation(origin, expectedSplash)) return false;
  }
  return restorePopupUnderlay(renderer, origin);
}

// The calls of a Rust owner (app/scene/kept.rs), under the render lock.
extern "C" PresentationSource::Replay xp_native_screen_mark() { return OwnedPresentation::mark(); }
extern "C" void xp_native_screen_keep(OwnedPresentation* next) { renderer.handoffPresentation(next); }
extern "C" bool xp_native_screen_release(const OwnedPresentation* screen) { return renderer.releaseKept(screen); }
#endif
