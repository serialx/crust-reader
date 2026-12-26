#pragma once
#include "HalStorage.h"
inline void esp_fill_random(uint8_t* p, size_t n) {
  card::event("random", "fixture", n);
  for (size_t i = 0; i < n; ++i) p[i] = 17 + i;
}
