#pragma once

#include "ListBandPresentation.h"

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include <xp_ui_koreader.h>

// Stack loan for one presentation or one replay of an existing receipt.
struct KOReaderBands {
  PresentationSource source;
  uint16_t capacity;
  bool settings;
  void* unusedHits;
  const ListBandPresentation::Receipt* original = nullptr;
  PresentationSource::Use use = nullptr;
  void* context = nullptr;
  DetachedRows* rows = nullptr;
  bool repeat = false;

  bool deliver(const XpUiScene&, const XpUiPaint&, const XpKoLabels&) const;
  bool prepare(ListBandPresentation&, const XpUiScene&, const XpUiPaint&, const XpKoLabels&) const;
};
#endif
