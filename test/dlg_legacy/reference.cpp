#include <qrcode.h>

#include <cassert>
#include <cstddef>
#include <memory>

namespace QrUtils {
bool encodeModules(const uint8_t*, size_t, uint8_t, uint8_t*, size_t);
}
static size_t request, logged;
static bool refuse;
template <class T>
std::unique_ptr<T> makeUniqueNoThrow(size_t bytes) {
  request = bytes;
  return refuse ? nullptr : std::make_unique<T>(bytes);
}
#define LOG_ERR(tag, format, value) logged = value
#include "caller.inc"

extern "C" size_t reference(const uint8_t* text, unsigned length, uint8_t version, uint8_t* bitmap) {
  const size_t n = qrcode_getBufferSize(version);
  request = logged = 0;
  assert(!QrUtils::encodeModules(text, length, version, nullptr, n) && logged == n && !request);
  assert(!QrUtils::encodeModules(text, length, version, bitmap, n - 1) && !request);
  refuse = true;
  assert(!QrUtils::encodeModules(text, length, version, bitmap, n) && logged == request);
  refuse = false;
  assert(QrUtils::encodeModules(text, length, version, bitmap, n));
  return request;
}
