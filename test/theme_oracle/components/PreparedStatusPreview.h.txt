#pragma once

#include "CrossPointSettings.h"

class GfxRenderer;

// These are independent samples. The gauge can change between its label and its layout measurement.
struct PreparedStatusPreview {
  CrossPointSettings::StatusBarSpec spec{};
  const char* title = "";
  const char* caption = nullptr;
  int hintsHeight = 0;
  int captionY = 0;
#if defined(XP_FBF_COMPARE) && XP_FBF_COMPARE
  int batteryIconY = 0;
#endif
  int statusHeight = 0;
  struct Metrics {
    int horizontalMargin, batteryWidth, batteryHeight;
  } metrics{};
  uint16_t batteryPercent = 0;
  uint16_t layoutPercent = 0;
  uint8_t batteryStyle = 0;
  bool charging = false;
  bool laneClockAvailable = false;
  bool validClock = false;
  bool captured = false;
  char clock[9]{};

  void paint(GfxRenderer& renderer);
};
