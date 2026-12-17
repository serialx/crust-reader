#pragma once
// Only BookKey's test IV is fixed. wolfSSL and mbedcrypto use host entropy.
inline void esp_fill_random(uint8_t* p, size_t n) {
  for (size_t i = 0; i < n; ++i) p[i] = i;
}
