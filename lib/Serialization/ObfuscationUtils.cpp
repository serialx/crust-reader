#include "ObfuscationUtils.h"

#include <Logging.h>
#include <esp_mac.h>
#include <mbedtls/base64.h>
#include <xp_settings.h>

#include <array>
#include <cstring>
#include <limits>

extern "C" {

constexpr size_t HW_KEY_LEN = 6;

const uint8_t* xp_store_key() {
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

int xp_store_encode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t len) {
  return mbedtls_base64_encode(dst, cap, n, src, len);
}
int xp_store_decode_base64(uint8_t* dst, size_t cap, size_t* n, const uint8_t* src, size_t len) {
  return mbedtls_base64_decode(dst, cap, n, src, len);
}
bool xp_store_reserve(String* dst, size_t size) { return dst->reserve(size); }
bool xp_store_append(String* dst, const uint8_t* data, size_t size) {
  return dst->concat(reinterpret_cast<const char*>(data), size) != 0;
}
}

namespace obfuscation {
String obfuscateToBase64(std::string_view plaintext) {
  String encoded;
  if (!xp_store_encode(&encoded, {reinterpret_cast<const uint8_t*>(plaintext.data()), plaintext.size()})) return {};
  return encoded;
}

std::string deobfuscateFromBase64(const char* encoded, bool* ok) {
  return deobfuscateFromBase64(encoded, std::numeric_limits<size_t>::max(), ok, nullptr);
}

std::string deobfuscateFromBase64(const char* encoded, const size_t maxDecodedLength, bool* ok, bool* tooLong) {
  std::string result;
  const XpStoreDecodeOps ops{&result, [](void* ctx, size_t size) {
                               auto& value = *static_cast<std::string*>(ctx);
                               value.resize(size);
                               return reinterpret_cast<uint8_t*>(value.data());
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
