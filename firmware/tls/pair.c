// Only the vendor library knows the sizes of RsaKey, WC_RNG and DecodedCert.
// As in the TLS bridge, all input loans end on return.
#include <stdlib.h>
#include <wolfssl/wolfcrypt/asn.h>
#include <wolfssl/wolfcrypt/error-crypt.h>
#include <wolfssl/wolfcrypt/pkcs12.h>
#include <wolfssl/wolfcrypt/rsa.h>
#include <wolfssl/wolfcrypt/settings.h>

typedef struct {
  RsaKey key;
  WC_RNG rng;
} Pair;

Pair* crust_pair_open(void) {
  Pair* pair = malloc(sizeof(Pair));
  if (!pair) return NULL;
  if (wc_InitRsaKey(&pair->key, NULL) == 0) {
    if (wc_InitRng(&pair->rng) == 0) return pair;
    wc_FreeRsaKey(&pair->key);
  }
  free(pair);
  return NULL;
}

void crust_pair_close(Pair* pair) {
  wc_FreeRsaKey(&pair->key);
  wc_FreeRng(&pair->rng);
  free(pair);
}

int crust_pair_generate(Pair* pair, byte* pub, word32* pub_size, byte* priv, word32* priv_size) {
  int rc = wc_MakeRsaKey(&pair->key, 1024, 65537, &pair->rng);
  if (rc != 0) return rc;
  int n = wc_RsaKeyToPublicDer(&pair->key, pub, *pub_size);
  if (n <= 0) return n;
  *pub_size = (word32)n;
  n = wc_RsaKeyToDer(&pair->key, priv, *priv_size);
  if (n > 0) *priv_size = (word32)n;
  return n;
}

int crust_pair_private(Pair* pair, byte* der, word32 size, const byte* data, word32 len, byte* out, word32 capacity,
                       int sign) {
  int n = ToTraditional(der, size);
  word32 pos = 0;
  int rc = wc_RsaPrivateKeyDecode(der, &pos, &pair->key, n < 0 ? size : (word32)n);
  if (rc != 0) return rc;
  if (sign) return wc_RsaSSL_Sign(data, len, out, capacity, &pair->key, &pair->rng);
  rc = wc_RsaFunction(data, len, out, &capacity, RSA_PRIVATE_ENCRYPT, &pair->key, &pair->rng);
  return rc == 0 ? (int)capacity : rc;
}

int crust_pair_public(Pair* pair, const byte* der, word32 size, const byte* data, word32 len, byte* out,
                      word32 capacity, int* bits) {
  word32 pos = 0;
  int rc = wc_RsaPublicKeyDecode(der, &pos, &pair->key, size);
  if (rc != 0) return rc;
  *bits = wc_RsaEncryptSize(&pair->key) * 8;
  return wc_RsaPublicEncrypt(data, len, out, capacity, &pair->key, &pair->rng);
}

int crust_pair_cert(const byte* der, word32 size, byte* spki, word32* len) {
  DecodedCert* cert = malloc(sizeof(DecodedCert));
  if (!cert) return MEMORY_E;
  wc_InitDecodedCert(cert, der, size, NULL);
  int rc = wc_ParseCert(cert, CERT_TYPE, NO_VERIFY, NULL);
  if (rc == 0) rc = wc_GetPubKeyDerFromCert(cert, spki, len);
  wc_FreeDecodedCert(cert);
  free(cert);
  return rc;
}

int crust_pair_memory(int rc) { return rc == MEMORY_E; }

void crust_pair_release(byte* key, byte* cert) {
  if (key) XFREE(key, NULL, DYNAMIC_TYPE_PUBLIC_KEY);
  if (cert) XFREE(cert, NULL, DYNAMIC_TYPE_PKCS);
}
