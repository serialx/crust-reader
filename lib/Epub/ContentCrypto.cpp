// Build only the pinned cryptography backend. These two native crypto
// operations are the unchanged SDK leaves used by OpdsBrowserNative.
#include <LcpLicense.h>

#include "../../freeink-sdk/libs/book/ContentProtection/src/WolfsslCrypto.cpp"

namespace freeink::content {
void lcpUserKey(Crypto& crypto, const char* passphrase, const size_t passphraseLen, uint8_t out[32]) {
  crypto.sha256(reinterpret_cast<const uint8_t*>(passphrase), passphraseLen, out);
}

bool lcpUnwrapContentKey(Crypto& crypto, const uint8_t devicePriv[32], const uint8_t epk[32], const uint8_t iv[12],
                         const uint8_t ct[32], const uint8_t tag[16], uint8_t out[32]) {
  uint8_t shared[32];
  if (!crypto.x25519SharedSecret(devicePriv, epk, shared)) return false;
  uint8_t kek[32];
  static constexpr char INFO[] = "lcp-key-wrap";
  if (!crypto.hkdfSha256(shared, sizeof(shared), reinterpret_cast<const uint8_t*>(INFO), sizeof(INFO) - 1, kek,
                         sizeof(kek))) {
    return false;
  }
  return crypto.aes256GcmDecrypt(kek, iv, ct, 32, tag, out);
}

}  // namespace freeink::content
