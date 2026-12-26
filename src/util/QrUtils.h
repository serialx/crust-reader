#pragma once
#include <cstddef>
#include <cstdint>

extern "C" bool xp_qr_encode(const uint8_t*, size_t, uint8_t, uint8_t*, size_t);

namespace QrUtils {
// Keep the existing catalog and reader resource slots until their owners remove them.
inline bool encodeModules(const uint8_t* text, size_t length, uint8_t version, uint8_t* bitmap, size_t bytes) {
  return xp_qr_encode(text, length, version, bitmap, bytes);
}
}  // namespace QrUtils
