#pragma once
#include <Arduino.h>
#define MSBFIRST 1
#define SPI_MODE0 0
struct SPISettings {
  uint32_t clock;
  SPISettings(uint32_t hz, int, int) : clock(hz) {}
};
struct Peripheral {
  void begin(int, int, int, int) {}
  void end() {}
  void beginTransaction(SPISettings) {}
  void endTransaction() {}
  uint8_t transfer(uint8_t value);
  void writeBytes(const uint8_t*, uint16_t);
};
inline Peripheral SPI;
