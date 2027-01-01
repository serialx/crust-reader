#pragma once
#include <GrayscaleCapabilities.h>
#include <xp_display.h>
namespace freeink { struct X3BandTransfer; }
class Panel {
 public:
  struct DeferredBaseline {
    void (*release)(DeferredBaseline*);
    freeink::X3BandTransfer* transfer;
  };
  static constexpr uint16_t DISPLAY_WIDTH = 800, DISPLAY_HEIGHT = 528;
  DeferredBaseline* pendingResidentBaseline() const;
  bool hasResidentBaseline() const;
  void swapIdleResidentSource(freeink::X3BandTransfer*&);
  const char* getControllerName() const;
  const char* getPanelName() const;
  void setReaderRefresh(bool);
  void setOverlayFullTone(bool);
  void imageGrayLevels(uint8_t*) const;
  void refreshVcom();
  bool displayRetainedGrayscaleOverlay(uint16_t, uint16_t, uint16_t, uint16_t, bool);
  void controllerIdle();
#if !FREEINK_BAND_ONLY
  uint8_t calibrateVcom();
#endif
};
