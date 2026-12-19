#pragma once
#include <Memory.h>
#include <freertos/FreeRTOS.h>
#include <freertos/semphr.h>
#include <xp_ui_keyboard.h>

#include "activities/Activity.h"
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
#include "components/ListBandPresentation.h"
#endif

enum class InputType { Text, Password, Url };

// A call-scoped descriptor for native parents. The App copies the spans during push.
class KeyboardEntryActivity {
 public:
  explicit KeyboardEntryActivity(GfxRenderer&, MappedInputManager&, std::string title = "Enter Text",
                                 std::string initialText = "", size_t maxLength = 0,
                                 InputType inputType = InputType::Text)
      : title(std::move(title)), initialText(std::move(initialText)), maxLength(maxLength), inputType(inputType) {}
  XpAppKeyboardLaunch launch() const;
  static XpUiKeyboardLayouts layouts();
  static XpUiKeyboardViewLayout viewLayout();
  static void paintChrome(GfxRenderer&, const MappedInputManager&, const XpUiCommand&, XpUiRect clip, XpAppText title,
                          const XpAppText* labels);

 private:
  std::string title, initialText;
  size_t maxLength;
  InputType inputType;
};

// Owned by the Rust keyboard for its entire lifetime, including pending pushes.
class KeyboardHardware {
 public:
  ~KeyboardHardware();
  bool ready() const { return textMutex != nullptr; }
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ListBandPresentation::Receipt* lastKeyboard() { return &history; }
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
