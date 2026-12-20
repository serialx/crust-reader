#include <BoardConfig.h>
#include <Branding.h>
#include <GfxRenderer.h>
#include <HalDisplay.h>
#include <HalGPIO.h>
#include <I18n.h>

#include <cstddef>

#include "CrossPointSettings.h"
#include "CrossPointState.h"
#include "components/UITheme.h"
#include "images/Logo120.h"
#include "images/MoonIcon.h"

extern GfxRenderer renderer;
struct SleepFacts {
  uint8_t mode, quickAfterTimeout, reader, crop, filter, orientation, readerOrientation;
  bool direct, ssd, ultra, metalio;
  int16_t width, height;
};
// Rust reads this record as #[repr(C)] sleep_device::Facts.
static_assert(offsetof(SleepFacts, mode) == 0 && offsetof(SleepFacts, quickAfterTimeout) == 1 &&
              offsetof(SleepFacts, reader) == 2 && offsetof(SleepFacts, crop) == 3 &&
              offsetof(SleepFacts, filter) == 4 && offsetof(SleepFacts, orientation) == 5 &&
              offsetof(SleepFacts, readerOrientation) == 6 && offsetof(SleepFacts, direct) == 7 &&
              offsetof(SleepFacts, ssd) == 8 && offsetof(SleepFacts, ultra) == 9 &&
              offsetof(SleepFacts, metalio) == 10 && offsetof(SleepFacts, width) == 12 &&
              offsetof(SleepFacts, height) == 14 && sizeof(SleepFacts) == 16);

extern "C" void xp_native_sleep_facts(SleepFacts* out) {
  *out = {SETTINGS.sleepScreen,
          SETTINGS.quickResumeSleepScreen,
          APP_STATE.lastSleepFromReader,
          SETTINGS.sleepScreenCoverMode,
          SETTINGS.sleepScreenCoverFilter,
          static_cast<uint8_t>(renderer.getOrientation()),
          SETTINGS.orientation,
          renderer.grayscaleCapabilities(HalDisplay::GrayscaleMode::Direct).supported(),
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
          BoardConfig::usesSsd1677BandPath(),
          BoardConfig::usesUltraChipX4BandPath(),
#else
          false,
          false,
#endif
#if FREEINK_DEVICE_METALIO_EINK4
          true,
#else
          false,
#endif
          static_cast<int16_t>(renderer.getScreenWidth()),
          static_cast<int16_t>(renderer.getScreenHeight())};
}
extern "C" void xp_native_sleep_bezel(int16_t* bottom, int16_t* left, uint8_t* radius) {
  int t, r, b, l;
  renderer.getOrientedViewableTRBL(&t, &r, &b, &l);
  *bottom = b;
  *left = l;
  const auto& board = BoardConfig::ACTIVE;
  *radius = board.bottomCornerRadius ? board.bottomCornerRadius : board.cornerRadius;
}
extern "C" void xp_native_sleep_log(bool entering) {
  LOG_DBG("ACT", "%s activity: Sleep", entering ? "Entering" : "Exiting");
}
extern "C" const uint8_t* xp_native_sleep_logo() { return Logo120; }
extern "C" const uint8_t* xp_native_sleep_moon() { return MoonIcon; }
extern "C" const char* xp_native_sleep_product() { return CRUST_PRODUCT_NAME; }
extern "C" void xp_native_sleep_orientation(uint8_t value) {
  renderer.setOrientation(static_cast<GfxRenderer::Orientation>(value));
}
extern "C" void xp_native_sleep_normalize() { display.setInverted(false); }
extern "C" void xp_native_sleep_vcom() {
  if (gpio.isUsbConnected()) display.refreshVcom();
}
extern "C" bool xp_native_sleep_gray_base(bool direct) {
  return renderer.displayGrayscaleBase(direct ? HalDisplay::GrayscaleMode::Direct
                                              : HalDisplay::GrayscaleMode::Absolute);
}
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern "C" void* xp_native_sleep_swap(void* parked) {
  auto* source = static_cast<freeink::X3BandTransfer*>(parked);
  display.swapIdleResidentSource(source);
  return source;
}
extern "C" void xp_native_sleep_abandon() { display.abandonResidentText(); }
#endif

#if !FREEINK_BAND_ONLY
#include <Bitmap.h>
#include <Memory.h>

#include "fontIds.h"

namespace {
bool drawSleepPopupPreservingFrame(const GfxRenderer& renderer) {
  const auto& metrics = UITheme::getInstance().getMetrics();
  const int frameThickness = metrics.popupFrameThickness;
  const int popupY = static_cast<int>(renderer.getScreenHeight() * metrics.popupTopOffsetRatio);
  const int popupHeight = renderer.getLineHeight(UI_12_FONT_ID) + metrics.popupMarginY * 2;
  const int bandTop = std::max(0, popupY - frameThickness);
  const int bandBottom = std::min(renderer.getScreenHeight(), popupY + popupHeight + frameThickness);
  const int bandHeight = bandBottom - bandTop;
  const size_t bandBytes = renderer.getRegionByteSize(0, bandTop, renderer.getScreenWidth(), bandHeight);

  auto savedBand = makeUniqueNoThrow<uint8_t[]>(bandBytes);
  if (!savedBand) {
    LOG_ERR("SLP", "OOM: sleep popup background (%u bytes)", static_cast<unsigned>(bandBytes));
    return false;
  }
  if (!renderer.copyRegionToBuffer(0, bandTop, renderer.getScreenWidth(), bandHeight, savedBand.get(), bandBytes)) {
    LOG_ERR("SLP", "Failed to save sleep popup background");
    return false;
  }

  GUI.drawPopup(renderer, tr(STR_ENTERING_SLEEP));
  if (!renderer.copyBufferToRegion(0, bandTop, renderer.getScreenWidth(), bandHeight, savedBand.get(), bandBytes)) {
    LOG_ERR("SLP", "Failed to restore sleep popup background");
    return false;
  }
  return true;
}

}  // namespace
extern "C" void xp_native_sleep_popup(bool preserve) {
  if (preserve)
    drawSleepPopupPreservingFrame(renderer);
  else
    GUI.drawPopup(renderer, tr(STR_ENTERING_SLEEP));
}
extern "C" void xp_native_sleep_invert() { renderer.invertScreen(); }
extern "C" void xp_native_sleep_icon(bool moon, int x, int y) {
  if (moon)
    renderer.drawImage(MoonIcon, x, y, 48, 48);
  else
    renderer.drawImage(Logo120, x, y, 120, 120);
}
extern "C" bool xp_native_sleep_rewind(Bitmap* bitmap) { return bitmap->rewindToData() == BmpReaderError::Ok; }
extern "C" bool xp_native_sleep_draw(Bitmap* bitmap, int x, int y, float cropX, float cropY, bool preserve) {
  return renderer.drawBitmap(*bitmap, x, y, renderer.getScreenWidth(), renderer.getScreenHeight(), cropX, cropY,
                             preserve);
}
extern "C" void xp_native_sleep_pixel(int x, int y, bool black) { renderer.drawPixel(x, y, black); }
extern "C" bool xp_native_sleep_absolute() { return renderer.grayPlanesAreAbsolute(); }
#endif
