#pragma once
#include <xp_web.h>

extern "C" {
typedef enum {
  XP_WEB_RANDOM,
  XP_WEB_SHA1,
  XP_WEB_SHA256,
  XP_WEB_AES_ENCRYPT,
  XP_WEB_AES_DECRYPT,
  XP_WEB_RSA_PRIVATE,
  XP_WEB_RSA_GENERATE,
  XP_WEB_RSA_PUBLIC,
  XP_WEB_RSA_SIGN,
  XP_WEB_PKCS12
} XpWebCryptoOp;
// Four C++ owned checked byte buffers live only for this request. allocate
// replaces a slot; clear releases all buffers, primitive results and password.
// call returns negative primitive errors (AES -2 means output/context OOM),
// otherwise output length or 1 for bool/void primitives. output borrows until clear.
typedef struct {
  const XpWebRpc* request;
  void (*initialize)(void*);
  uint8_t* (*allocate)(void*, uint32_t slot, size_t);
  int32_t (*decode)(XpWebText, uint8_t*, size_t);
  ptrdiff_t (*call)(void*, uint32_t, XpWebText, XpWebText, XpWebText, uint8_t*, size_t);
  XpWebText (*output)(void*, uint32_t);
  XpWebText (*last_error)(void*);
  void (*password)(void*, XpWebText);
  bool (*encode)(void*, XpWebText input, XpWebText* encoded);
  void (*clear)(void*);
  void (*oom)(void*, const char*);
} XpWebCrypto;
void xp_web_crypto(void*, const XpWebCrypto*);
}
