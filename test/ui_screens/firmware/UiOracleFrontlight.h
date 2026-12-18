#pragma once

#include <xp_hal.h>

#include <cstdint>

// Inert capability/state facade for emulator pixels; no bus or SDK calls.
class UiOracleFrontlight {
 public:
  void configure(bool colorTemperature) {
    detected = true;
    color = colorTemperature;
    state.brightness = 60;
    temperature = color ? 40 : 0;
    state.lit = true;
  }
  void begin(uint8_t, uint8_t, bool) {}
  XpHalLight* lightState() { return &state; }
  void writeOutput(uint8_t) {}
  void writeWarmth(uint8_t value) { setWarmth(value); }
  bool present() const { return detected; }
  bool hasColorTemperature() const { return color; }
  uint8_t brightness() const { return state.brightness; }
  uint8_t warmth() const { return temperature; }
  bool isOn() const { return state.lit; }
  void setBrightness(uint8_t value) { state.brightness = value > 100 ? 100 : value; }
  void setWarmth(uint8_t value) { temperature = color ? (value > 100 ? 100 : value) : 0; }
  void setOn(bool value) { state.lit = value; }

 private:
  bool detected = false;
  bool color = false;
  XpHalLight state{60, false};
  uint8_t temperature = 0;
};

extern UiOracleFrontlight uiOracleFrontlight;
