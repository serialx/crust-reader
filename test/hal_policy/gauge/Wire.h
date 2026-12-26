#pragma once

#include <cstdint>

struct TwoWire {
  void begin(int, int, uint32_t) {}
  void setTimeOut(int) {}
  uint32_t getTimeOut() const { return 50; }
  void beginTransmission(uint8_t) {}
  void write(uint8_t value) { reg = value; }
  int endTransmission(bool = true) { return 0; }
  uint8_t requestFrom(uint8_t address, uint8_t length, uint8_t stop = 1);
  int read();

  uint8_t reg = 0;
  uint8_t bytes[2]{};
  unsigned index = 0;
};

inline TwoWire Wire;
