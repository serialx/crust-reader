#pragma once
#include <Memory.h>
#include <PanelDrivers.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_ui_keyboard.h>

#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "components/ListBandPresentation.h"
#endif

class GfxRenderer;
class MappedInputManager;

namespace KeyboardEntryActivity {
XpUiKeyboardLayouts layouts();
XpUiKeyboardViewLayout viewLayout();
void paintChrome(GfxRenderer&, const MappedInputManager&, const XpUiCommand&, XpUiRect clip, XpAppText title,
                 const XpAppText* labels);
}  // namespace KeyboardEntryActivity

// Owned by the Rust keyboard for its entire lifetime, including pending pushes.
class KeyboardHardware {
 public:
  ~KeyboardHardware();
  bool ready() const { return textMutex != nullptr; }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ListBandPresentation::Receipt* lastKeyboard() {
    // Rust checks the receipt address against the active hardware before copying it.
    static_assert(offsetof(KeyboardHardware, history) == 0);
    return &history;
  }
#endif
  void textLock(bool acquire) {
    if (acquire)
      xSemaphoreTake(textMutex, portMAX_DELAY);
    else
      xSemaphoreGive(textMutex);
  }

 private:
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ListBandPresentation::Receipt history{};
#endif
  StaticSemaphore_t textMutexStorage{};
  SemaphoreHandle_t textMutex = xSemaphoreCreateMutexStatic(&textMutexStorage);
};
