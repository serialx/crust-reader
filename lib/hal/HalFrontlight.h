#pragma once

#include <FrontlightManager.h>
#include <xp_hal.h>

// Thin firmware HAL over the SDK frontlight manager. It is inert on boards
// without a frontlight, so callers do not need board-specific conditionals.
class HalFrontlight {
 public:
  static HalFrontlight& getInstance() { return instance; }

  void begin(uint8_t brightness, uint8_t warmth, bool on);

  bool present() const { return manager.present(); }
  bool hasColorTemperature() const { return manager.hasColorTemperature(); }

  void setBrightness(uint8_t percent);
  void setWarmth(uint8_t warmPercent);
  void setOn(bool on);

  // Borrowed synchronously; policy and selected brightness stay in the Rust state.
  // cppcheck-suppress functionStatic // Returns this instance's Rust light state.
  XpHalLight* lightState() { return &state; }
  void writeOutput(uint8_t brightness) { manager.setBrightness(brightness); }
  void writeWarmth(uint8_t warmth) { manager.setColorTemperature(warmth); }

  // cppcheck-suppress functionStatic // Reads this instance's Rust light state.
  uint8_t brightness() const { return state.brightness; }
  uint8_t warmth() const { return manager.colorTemperature(); }
  // cppcheck-suppress functionStatic // Reads this instance's Rust light state.
  bool isOn() const { return state.lit; }

 private:
  HalFrontlight() = default;

  FrontlightManager manager;
  // The SDK represents off as brightness 0. Keep the selected brightness so
  // toggling back on restores it.
  XpHalLight state{60, false};

  static HalFrontlight instance;
};

#define Frontlight HalFrontlight::getInstance()
