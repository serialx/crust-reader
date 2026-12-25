// What SdFat 2.3.1 needs from Arduino on the host. Included before every SdFat source.
#pragma once
#include <cstddef>
#include <cstdint>
class __FlashStringHelper;
extern "C" uint32_t millis();
extern "C" uint32_t micros();
inline void delay(uint32_t) {}
inline void delayMicroseconds(uint32_t) {}
inline void yield() {}
