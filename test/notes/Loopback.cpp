#include "Loopback.h"

#include <SecureHttpClient.h>

#include <cassert>
#include <cstdlib>

namespace loopback {
// WiFiClient in the TLS fixture can only dial 127.0.0.1. The pinned SDK
// serializes every request and parses the response with its normal timeout.
int request(const std::string& url, const Headers& headers, const char* method, const uint8_t* data, size_t length,
            const Sink& sink, bool& complete) {
  loopbackPort = static_cast<uint16_t>(std::atoi(std::getenv("NOTES_PORT")));
  freeink::SecureHttpClient http;
  http.setInsecure();
  assert(http.begin(url));
  for (const auto& [key, value] : headers) http.addHeader(key, value);
  const int status = http.sendRequest(method, data, length, sink);
  complete = http.responseComplete();
  return status;
}
}  // namespace loopback
