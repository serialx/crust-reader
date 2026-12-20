#pragma once
#include <FreeInkUIGfxRenderer.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>

#include "activities/Activity.h"

class WifiSelectionActivity final : public Activity {
 public:
  enum class PopupAfter : uint8_t { None, Cancel, Connect, AnyResult };

 private:
  friend struct WifiPhysical;
  // Rust releases this target before its command buffer, then destroys the wrapper.
  union {
    freeink::ui::GfxRendererTarget textTarget;
  };
  bool resourcesLive = true;
  void releaseResources();
  const bool allowAutoConnect;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  PopupAfter popupAfter = PopupAfter::None;
  bool returningToPopup = false;
#endif
  StaticSemaphore_t resourceMutexStorage{};
  SemaphoreHandle_t resourceMutex = xSemaphoreCreateMutexStatic(&resourceMutexStorage);

 public:
  WifiSelectionActivity(GfxRenderer&, MappedInputManager&, bool autoConnect = true);
  WifiSelectionActivity(GfxRenderer& renderer, MappedInputManager& input, PopupAfter when)
      : WifiSelectionActivity(renderer, input) {
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
    popupAfter = when;
#endif
  }
  ~WifiSelectionActivity() override;
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  void setRestartHandoff() { popupAfter = PopupAfter::AnyResult; }
  bool needsPopupHandoff() const { return returningToPopup; }
#endif
  bool preventAutoSleep() override { return true; }
};
