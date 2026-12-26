#include "ObfuscationUtils.h"

#include <esp_mac.h>
#include <mbedtls/base64.h>
#include <xp_settings.h>

#include <array>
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
// Keep native row strings in their original allocation domain.
uint8_t* xp_store_resize_text(std::string* value, size_t size) {
  value->resize(size);
  return reinterpret_cast<uint8_t*>(value->data());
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
  if (!xp_store_decode(&result, encoded, maxDecodedLength, ok, tooLong)) return {};
  return result;
}

}  // namespace obfuscation
