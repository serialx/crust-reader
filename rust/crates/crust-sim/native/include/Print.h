#pragma once
#include <Arduino.h>
struct Print {
  virtual size_t write(uint8_t) = 0;
  virtual size_t write(const uint8_t*, size_t) = 0;
};
