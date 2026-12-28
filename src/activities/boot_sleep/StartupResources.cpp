#include <Branding.h>
#include <GfxRenderer.h>
#include <HalSystem.h>
#include <Logging.h>
#include <xp_ui_boot.h>

#include "activities/ActivityManager.h"
#include "components/UITheme.h"

extern GfxRenderer renderer;

extern "C" const char* const XP_BOOT_VERSION = CROSSPOINT_VERSION;
extern "C" const char* const XP_BOOT_PRODUCT = CRUST_PRODUCT_NAME;

struct ReaderView {
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads View in boot, selection and manual.
  int16_t width, height, hints;
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads View in selection, manual and chapters.
  int16_t top, spacing, header, side, menu, row;
  // cppcheck-suppress unusedStructMember // reader_layout.rs reads View in selection.
  uint8_t radius;
};
extern "C" ReaderView xp_reader_view() {
  const auto& m = UITheme::getInstance().getMetrics();
  return {int16_t(renderer.getScreenWidth()), int16_t(renderer.getScreenHeight()),
          int16_t(m.buttonHintsHeight),       int16_t(m.topPadding),
          int16_t(m.verticalSpacing),         int16_t(m.headerHeight),
          int16_t(m.contentSidePadding),      int16_t(m.menuSpacing),
          int16_t(m.listRowHeight),           uint8_t(m.controlRadius)};
}

extern "C" const char* xp_boot_panic() { return HalSystem::panicReason(); }

// Also the emulator's breakpoint before the splash is replaced.
extern "C" void logStartupActivity(bool crash, bool entering) {
  LOG_DBG("ACT", "%s activity: %s", entering ? "Entering" : "Exiting", crash ? "Crash" : "Boot");
}

extern "C" void xp_boot_forget([[maybe_unused]] void* slot) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !(defined(XP_FBF_COMPARE) && XP_FBF_COMPARE)
  renderer.forgetPresentation(static_cast<const PresentationSource*>(slot));
#endif
}

extern "C" void xp_boot_failed() {
  assert(false && "boot screen allocation failed");
  abort();
}

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "images/Logo120.h"

#if UINTPTR_MAX == UINT32_MAX
using Ops = DetachedRows::Operations;
static_assert(sizeof(PresentationSource) == 8 && alignof(PresentationSource) == 4 &&
              offsetof(PresentationSource, owner) == 0 && offsetof(PresentationSource, replay) == 4);
static_assert(sizeof(PresentationRows) == 16 && alignof(PresentationRows) == 4 &&
              offsetof(PresentationRows, owner) == 0 && offsetof(PresentationRows, paint) == 4 &&
              offsetof(PresentationRows, popup) == 8 && offsetof(PresentationRows, redrawScratch) == 12);
static_assert(sizeof(Ops) == 28 && alignof(Ops) == 4 && offsetof(Ops, band) == 0 && offsetof(Ops, release) == 4 &&
              offsetof(Ops, prepare) == 8 && offsetof(Ops, releasePixels) == 12 && offsetof(Ops, redrawScratch) == 16 &&
              offsetof(Ops, planBytes) == 20 && offsetof(Ops, allBandsPrepared) == 24);
static_assert(sizeof(XpDisplaySource) == 24 && alignof(XpDisplaySource) == 4 &&
              offsetof(XpDisplaySource, struct_size) == 0 && offsetof(XpDisplaySource, ctx) == 4 &&
              offsetof(XpDisplaySource, scratch) == 8 && offsetof(XpDisplaySource, capacity) == 12 &&
              offsetof(XpDisplaySource, rows) == 16 && offsetof(XpDisplaySource, width) == 18 &&
              offsetof(XpDisplaySource, paint) == 20);
#endif

extern "C" const uint8_t* xp_native_splash_logo() { return Logo120; }

extern "C" void xp_native_splash_publish(PresentationSource::Replay replay) {
  renderer.publishPresentation(&renderer, replay);
}

extern "C" void xp_native_splash_adopt(DetachedRows* out, void* owner, const DetachedRows::Operations* operations) {
  out->adopt(owner, *operations);
}
#endif
