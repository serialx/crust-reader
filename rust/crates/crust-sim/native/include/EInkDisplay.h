#pragma once
#include <FreeInkDisplay.h>

// Keep the SDK's X3 profile selection, geometry and renderer-facing types.
// The probe owns the bus and controller state in place of ESP-IDF's SPI driver.
class EInkDisplay : public freeink::FreeInkDisplay {
 public:
  using FreeInkDisplay::FreeInkDisplay;
  void setDisplayX3();
  void begin();
  void requestResync(uint8_t);
  bool hasResidentBaseline() const;
  bool setResidentTextSource(XpDisplaySource*, bool);
  void displayBuffer(RefreshMode, bool);
  using FreeInkDisplay::displayGrayscaleBase;
  void displayGrayscaleBase(RefreshMode, bool);
};
