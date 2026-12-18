#pragma once
#include <xp_ui_boot.h>

#include "activities/RustActivityAdapter.h"

class BootUiActivity : public RustActivityAdapter {
 public:
  void loop() override {}
  void render(RenderLock&&) override {}

 protected:
  using RustActivityAdapter::RustActivityAdapter;
  // Image/gray views publish together; a later successful hint cannot hide failure.
  class ViewPublication {
    BootUiActivity& owner;

   public:
    explicit ViewPublication(BootUiActivity& owner) : owner(owner) {
      owner.deferPublication = true;
      owner.viewsValid = true;
    }
    ~ViewPublication() {
      owner.deferPublication = false;
      if (owner.viewsValid) owner.publishRustScene(XpUiScene{});
    }
  };
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  struct SleepStandby {
    std::unique_ptr<XpUiCommand[]> commands;
    std::unique_ptr<ListBandPresentation> frame;
    freeink::X3BandTransfer* parked = nullptr;
    ~SleepStandby() {
      if (parked) display.swapIdleResidentSource(parked);
    }
  };
  struct ImageErrorReplay {
    PresentationSource::Use use;
    void* context;
    DetachedRows* detached;
    bool presented = false;
  };
  bool reserveSleepScreen(SleepStandby& standby, bool dark);
#endif
  struct ViewData {
    const char* subtitle = nullptr;
    const char* error = nullptr;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    union {
      DetachedRows* underlay = nullptr;
      SleepStandby* standby;
    };
    ImageErrorReplay* imageError = nullptr;
#endif
  };
  bool paintBootView(XpUiBootView view, XpUiRefresh refresh, const ViewData& data, uint16_t flags = 0);
  bool paintBootView(XpUiBootView view, XpUiRefresh refresh) { return paintBootView(view, refresh, ViewData{}); }
  XpUiPaint rustResources() override;
  virtual void drawBootHints();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  static constexpr uint16_t darkSleep = 1;
#endif

 private:
  template <uint16_t Capacity>
  bool paintBootViewWithCapacity(XpUiBootView view, XpUiRefresh refresh, const ViewData& data, uint16_t flags);
  bool paintBootViewInto(XpUiBootView view, XpUiRefresh refresh, const ViewData& data, uint16_t flags,
                         const XpUiBuffer& buffer);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  bool paintImageErrorBands(const XpUiScene& scene, ImageErrorReplay* replay);
  bool presentMoonScene(const XpUiScene& scene, DetachedRows& underlay);
  bool presentSleepScene(const XpUiScene& scene, bool invert, SleepStandby* standby);
#endif
  const ViewData* activeView = nullptr;
  bool deferPublication = false, viewsValid = true;
  const char* resourceText(uint32_t handle) const;
};
