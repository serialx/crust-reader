#include "BookmarkSync.h"

#include <mbedtls/sha256.h>

// The server uses the first eight SHA-256 bytes as lowercase hexadecimal.
extern "C" bool xp_bookmark_digest(XpAppText xpath, uint8_t* out) {
  uint8_t digest[32];
  if (mbedtls_sha256(xpath.data, xpath.len, digest, 0) != 0) return false;
  constexpr char hex[] = "0123456789abcdef";
  for (size_t i = 0; i < 8; ++i) {
    out[2 * i] = hex[digest[i] >> 4];
    out[2 * i + 1] = hex[digest[i] & 15];
  }
  return true;
}
