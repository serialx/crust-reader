#include "ObfuscationUtils.h"

#include <Logging.h>
#include <esp_mac.h>
#include <mbedtls/base64.h>
#include <xp_settings.h>

#include <algorithm>
#include <array>
#include <cstring>
#include <limits>

namespace obfuscation {

constexpr size_t HW_KEY_LEN = 6;

const uint8_t* getHwKey() {
  // Function-local static initialization is synchronized by C++, including
  // on dual-core targets. The previous hand-rolled boolean could expose a
  // partially initialized key to another task.
  static const std::array<uint8_t, HW_KEY_LEN> key = [] {
    std::array<uint8_t, HW_KEY_LEN> value{};
    esp_efuse_mac_get_default(value.data());
    return value;
  }();
  return key.data();
}

void xorTransform(std::string& data) {
  xp_store_xor(reinterpret_cast<uint8_t*>(data.data()), data.size(), getHwKey(), HW_KEY_LEN);
}

String obfuscateToBase64(std::string_view plaintext) {
  String encoded;
  if (plaintext.empty()) return encoded;
  const size_t groups = plaintext.size() / 3 + (plaintext.size() % 3 != 0);
  if (groups > std::numeric_limits<unsigned>::max() / 4 || !encoded.reserve(4 * groups)) return {};
  // Multiples of both the hardware key and a base64 quantum keep chunks independent.
  uint8_t plain[48];
  unsigned char output[65];
  while (!plaintext.empty()) {
    const size_t count = std::min(plaintext.size(), sizeof(plain));
    memcpy(plain, plaintext.data(), count);
    xp_store_xor(plain, count, getHwKey(), HW_KEY_LEN);
    size_t size = 0;
    if (mbedtls_base64_encode(output, sizeof(output), &size, plain, count) != 0 ||
        !encoded.concat(reinterpret_cast<const char*>(output), size))
      return {};
    plaintext.remove_prefix(count);
  }
  return encoded;
}

std::string deobfuscateFromBase64(const char* encoded, bool* ok) {
  return deobfuscateFromBase64(encoded, std::numeric_limits<size_t>::max(), ok, nullptr);
}

std::string deobfuscateFromBase64(const char* encoded, const size_t maxDecodedLength, bool* ok, bool* tooLong) {
  std::string result;
  const XpStoreDecodeOps ops{
      &result, getHwKey,
      [](void* ctx, size_t size) {
        auto& value = *static_cast<std::string*>(ctx);
        value.resize(size);
        return reinterpret_cast<uint8_t*>(value.data());
      },
      [](uint8_t* dst, size_t capacity, size_t* size, const uint8_t* src, size_t len) -> int32_t {
        return mbedtls_base64_decode(dst, capacity, size, src, len);
      }};
  int32_t error = 0;
  const auto status = xp_store_decode(reinterpret_cast<const uint8_t*>(encoded), encoded ? strlen(encoded) : 0,
                                      maxDecodedLength, &ops, &error);
  if (ok) *ok = status == 0;
  if (tooLong) *tooLong = status == 3;
  if (status == 2) LOG_ERR("OBF", "Base64 decode size query failed (ret=%d)", static_cast<int>(error));
  if (status == 4) LOG_ERR("OBF", "Base64 decode failed (ret=%d)", static_cast<int>(error));
  if (status != 0) return {};
  return result;
}

}  // namespace obfuscation
