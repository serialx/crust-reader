#include <GfxRenderer.h>
#ifdef ENABLE_SERIAL_CONTROL
#include <Logging.h>

#include "util/SerialControl.h"
#endif
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
extern GfxRenderer renderer;

// The caller holds the render lock through capture and publication. Only the
// detached owner survives exit. Native nested receipts retain their own loans.
extern "C" bool xp_native_sleep_capture(bool quick, bool repeat, void** owner, const DetachedRows::Operations** ops) {
  DetachedRows rows;
  rows.allowChangedSource = quick;
  rows.forSleep = true;
  const auto* source = renderer.displayedSource();
  const bool taken = source && source->captureDetachedRows(rows, repeat);
#ifdef ENABLE_SERIAL_CONTROL
  if (SerialControl::sleepRestartArmed()) {
    LOG_INF("SLPD", "capture=%s", taken ? "taken" : source ? "refused" : "no-source");
  }
#endif
  if (!taken) return false;
  rows.take(*owner, *ops);
  return true;
}

extern "C" void xp_native_replay_publish(void* owner, PresentationSource::Replay replay) {
  renderer.publishPresentation(owner, replay);
}

extern "C" const PresentationSource* xp_native_sleep_displayed() { return renderer.displayedSource(); }

extern "C" void xp_native_sleep_unpublish(void* owner) { renderer.endSleepUnderlay(owner); }
#endif
