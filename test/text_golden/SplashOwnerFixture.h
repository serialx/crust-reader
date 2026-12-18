#pragma once

#include <PreparedScreenText.h>

#include "ScreenHeap.h"
#include "SplashFaults.h"
#include "components/BootSplashPresentation.h"
#include "components/SimpleScreenFonts.h"

namespace {
const char* splashTitle = "Crust Reader";
unsigned splashFontRefusals;
struct ObservedSplashFonts : SimpleScreenFonts {
  using SimpleScreenFonts::SimpleScreenFonts;
  bool prepareBands() {
    const bool sealed = SimpleScreenFonts::prepareBands();
    splashFontRefusals += !sealed;
    return sealed;
  }
};
struct Activity {
  void onEnter() {}
};
struct BootActivity : Activity {
  GfxRenderer& renderer;
  HalDisplay& display;
  unsigned publishes = 0, rejections = 0;
  void onEnter();
  struct Publication {
    XpUiScene scene{};
    bool ready = false;
  } publication;
  XpUiSceneGate gate{};
  struct ModelLock {
    explicit ModelLock(BootActivity&) {}
  };
  Publication* rustPublication() { return &publication; }
  bool rustSceneCurrent() const { return true; }
  void requestUpdate() { std::exit(1); }
  void rejectRustScene();
  void publishRustScene(const XpUiScene&);
  void finishPaintedScene(const XpUiScene&, bool);
  void rustSceneFailed() { ++rejections; }
  void rustPublished() {
    screenHeap::requireReleased();
    assert(!splashScratchLive);
    const auto* fonts = renderer.getFontMap().raw();
    if (splashFault == SplashFault::Fonts) {
      assert(!xp_font_screen_begin(fonts));
      assert(xp_font_screen_end(fonts));
    }
    assert(xp_font_screen_begin(fonts) && xp_font_screen_end(fonts));
    ++publishes;
  }
};
using RustActivityAdapter = BootActivity;
#define FREEINK_DEVICE_X3 1
#define CROSSPOINT_VERSION "1.2.3"
#define CRUST_PRODUCT_NAME splashTitle
#define STR_BOOTING "Booting…"
#define tr(key) key
#define SimpleScreenFonts ObservedSplashFonts
#include "splash_owner.inc"

// Frozen buffered reference for comparison faults and profile pixels.
void BootActivity::onEnter() {
  BootSplashPresentation splash(renderer, CROSSPOINT_VERSION, CRUST_PRODUCT_NAME, tr(STR_BOOTING));
  XpUiScene scene{};
  {
    PreparedScreenText text(renderer);
    SimpleScreenFonts fonts(renderer);
    const auto resources = splash.resources();
    if (!splash.prepare(scene) || !renderer.drawUiScene(scene, &resources)) {
      rejectRustScene();
      return;
    }
    if (fonts.prepareBands()) renderer.compareUiBands(scene, &resources, text);
  }
  finishPaintedScene(scene, true);
}
#undef SimpleScreenFonts
#undef tr
#undef STR_BOOTING
#undef CRUST_PRODUCT_NAME
#undef CROSSPOINT_VERSION
#undef FREEINK_DEVICE_X3
}  // namespace
