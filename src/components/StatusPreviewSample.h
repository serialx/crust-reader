#pragma once

#include <xp_status_preview.h>

struct StatusPreviewSample {
  XpEpubStatusFacts facts{};
  uint16_t layoutPercent{};
  int16_t captionX{}, captionY{};
};
