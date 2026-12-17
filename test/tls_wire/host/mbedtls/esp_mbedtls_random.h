#pragma once
#include <stdlib.h>
inline int mbedtls_esp_random(void*, unsigned char* data, size_t size) {
  arc4random_buf(data, size);
  return 0;
}
