#include <stddef.h>
#include <stdint.h>

#include "libsha1/libsha1.h"

// Both host transports use the library's portable SHA-1 in place of the ESP primitive.
void digest(const unsigned char* key, size_t n, const unsigned char* suffix, size_t len, unsigned char* hash) {
  SHA1_CTX c;
  SHA1Init(&c);
  SHA1Update(&c, key, n);
  if (len) SHA1Update(&c, suffix, len);
  SHA1Final(hash, &c);
}
void esp_sha(int type, const unsigned char* input, size_t n, unsigned char* hash) { digest(input, n, NULL, 0, hash); }
