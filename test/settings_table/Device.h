#pragma once
// Just enough of the device headers to compile the SDK's BoardConfig.h.
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
enum { LOW, HIGH, INPUT, OUTPUT, INPUT_PULLUP, OUTPUT_OPEN_DRAIN };
enum gpio_num_t : int {};
inline void pinMode(int, int) {}
inline void digitalWrite(int, int) {}
inline int digitalRead(int) { return 0; }
inline void delay(int) {}
inline void delayMicroseconds(int) {}
inline unsigned long millis() { return 0; }
inline int gpio_hold_dis(gpio_num_t) { return 0; }
inline int gpio_hold_en(gpio_num_t) { return 0; }
inline int gpio_set_level(gpio_num_t, int) { return 0; }
inline void gpio_deep_sleep_hold_en() {}
inline void esp_sleep_config_gpio_isolate() {}
inline int esp_rom_printf(const char*, ...) { return 0; }
struct HardwareSerial {};
inline HardwareSerial Serial, Serial0;
inline struct {
  bool begin(int, int, int) { return false; }
  void end() {}
  void setTimeOut(int) {}
  void beginTransmission(int) {}
  void write(uint8_t) {}
  int endTransmission(bool = true) { return 1; }
  int requestFrom(uint8_t, uint8_t, uint8_t) { return 0; }
  int read() { return 0; }
} Wire;
