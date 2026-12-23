// Reference only. The native label owner as the firmware shipped it before the viewer moved to Rust (RP30).
// p19, p20, h2 and dictionary_ui compare the Rust owner in app/epub/render/actions.rs with it.
#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3 && !defined(XP_HOME_BAND_TEST)
// Only flash strings and their progress values survive the update.
struct ReaderActionLabels {
  static constexpr uint8_t noProgress = UINT8_MAX;
  const char* messages[2]{};
  uint8_t progress[2]{noProgress, noProgress};
};

struct ReaderActionPresentation {
  using Remember = bool (*)(void*, const ReaderActionLabels&);
  static bool prepare(ListBandPresentation&, const ReaderActionLabels&);
  static bool replay(GfxRenderer&, PresentationSource root, PresentationSource::Replay paintPage,
                     ReaderActionLabels labels, Remember, PresentationSource::Use, void*, DetachedRows*, bool);

 private:
  struct Active;
  struct Detached;
};
#endif
