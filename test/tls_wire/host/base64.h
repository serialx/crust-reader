#pragma once
#include <mbedtls/base64.h>

#include <cstring>
#include <string>
namespace base64 {
inline std::string encode(const uint8_t* bytes, size_t n) {
  std::string result(4 * ((n + 2) / 3) + 1, '\0');
  size_t len;
  if (mbedtls_base64_encode(reinterpret_cast<uint8_t*>(result.data()), result.size(), &len, bytes, n)) abort();
  result.resize(len);
  return result;
}
inline std::string encode(const char* p) { return encode(reinterpret_cast<const uint8_t*>(p), strlen(p)); }
}  // namespace base64
