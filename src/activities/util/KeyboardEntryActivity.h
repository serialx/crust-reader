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

// Constructor compatibility and physical services; the App owns the Rust keyboard.
class KeyboardEntryActivity : public Activity {
 public:
  explicit KeyboardEntryActivity(GfxRenderer& renderer, MappedInputManager& mappedInput,
                                 std::string title = "Enter Text", std::string initialText = "",
                                 const size_t maxLength = 0, InputType inputType = InputType::Text);
  ~KeyboardEntryActivity() override;
  bool preventAutoSleep() override { return true; }
  XpAppKeyboardLaunch launch() const;
  void releaseLaunch();
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  ListBandPresentation::Receipt* lastKeyboard() { return released ? &history : nullptr; }
#endif
  void textLock(bool acquire) {
    if (acquire)
      xSemaphoreTake(textMutex, portMAX_DELAY);
    else
      xSemaphoreGive(textMutex);
  }
  static XpUiKeyboardLayouts layouts();
  static XpUiKeyboardMetrics metricsFor(GfxRenderer& renderer);
  XpUiKeyboardMetrics metrics() const { return metricsFor(renderer); }
  XpUiKeyboardViewLayout viewLayout() const;
  static void paintKey(GfxRenderer&, const XpUiCommand&, const XpUiKeyboardPaintKey&, uint8_t layout, bool symbols,
                       bool modeAbc);
  static void paintChrome(GfxRenderer&, const MappedInputManager&, const XpUiCommand&, XpUiRect clip, XpAppText title,
                          const XpAppText* labels);
  GfxRenderer& displayRenderer() { return renderer; }
  MappedInputManager& keyboardInput() { return mappedInput; }

 private:
  struct LaunchValues {
    std::string title, initialText;
    size_t maxLength;
  };
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  // The editable owner has already copied both launch strings before a frame can publish.
  union {
    LaunchValues fields;
    ListBandPresentation::Receipt history;
  };
  static_assert(sizeof(ListBandPresentation::Receipt) <= sizeof(LaunchValues));
  uint8_t inputType;
  bool released = false;
#else
  LaunchValues fields;
  InputType inputType;
#endif
  StaticSemaphore_t textMutexStorage{};
  SemaphoreHandle_t textMutex = xSemaphoreCreateMutexStatic(&textMutexStorage);
};
