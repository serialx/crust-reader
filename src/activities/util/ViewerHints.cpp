#include <PanelDrivers.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <PreparedScreenText.h>

extern GfxRenderer renderer;

// The shared text cursor is still native. The viewer owns the page, strips,
// fonts and mapped labels for the duration of this one prepared plane.
extern "C" int32_t xp_viewer_hint_next(void* pass, bool preparing);
extern "C" bool xp_native_viewer_labels(void* pass) {
  PreparedScreenText labels(renderer);
  labels.beginPreparation();
  int32_t rows = xp_viewer_hint_next(pass, true);
  if (rows < 0 || !labels.finishPass()) return false;
  while (rows) {
    if (!labels.beginBand()) return false;
    rows = xp_viewer_hint_next(pass, false);
    if (rows < 0 || !labels.finishPass()) return false;
  }
  return true;
}
#endif
