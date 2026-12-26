#pragma once
#include <cstdint>
#include <cstdlib>
inline bool deviceSecret(uint8_t (&out)[32]) {
  for (uint8_t i = 0; i < 32; ++i) out[i] = i;
  return true;
}
