#pragma once
#if defined(__APPLE__)
#include <CommonCrypto/CommonDigest.h>
#else
extern "C" {
#include "freeink-sdk/libs/font/FreeInkFont/third_party/freetype/src/base/md5.h"
}
#endif

#include <cstdint>
#include <cstring>
#include <string>
class MD5Builder {
#if defined(__APPLE__)
  CC_MD5_CTX ctx{};
#else
  MD5_CTX ctx{};
#endif
  unsigned char digest[16]{};

 public:
#if defined(__APPLE__)
  void begin() { CC_MD5_Init(&ctx); }
  void add(const char* s) { CC_MD5_Update(&ctx, s, CC_LONG(strlen(s))); }
  void add(uint8_t* s, size_t n) { CC_MD5_Update(&ctx, s, CC_LONG(n)); }
  void calculate() { CC_MD5_Final(digest, &ctx); }
#else
  void begin() { MD5_Init(&ctx); }
  void add(const char* s) { MD5_Update(&ctx, s, strlen(s)); }
  void add(uint8_t* s, size_t n) { MD5_Update(&ctx, s, n); }
  void calculate() { MD5_Final(digest, &ctx); }
#endif
  std::string toString() {
    std::string r;
    for (auto b : digest) {
      r += "0123456789abcdef"[b >> 4];
      r += "0123456789abcdef"[b & 15];
    }
    return r;
  }
};
