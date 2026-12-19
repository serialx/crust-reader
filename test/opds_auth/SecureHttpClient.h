#pragma once

// Keep the SDK URL parser and resolver. Replace only the network calls made
// directly by OpdsImplicitAuth, which bypasses the injected OpdsTransport.
#define SecureHttpClient UrlClient
#include <SecureNet/include/SecureHttpClient.h>
#undef SecureHttpClient

#include <cassert>

namespace freeink {
using Headers = std::vector<std::pair<std::string, std::string>>;

struct Reply {
  int status;
  Headers headers;
  std::string page;
};

class SecureHttpClient : public UrlClient {
 public:
  bool begin(const std::string& url);
  void setTimeout(uint32_t ms) { assert(ms == 30000); }
  void setUserAgent(const std::string& agent) { addHeader("User-Agent", agent); }
  void addHeader(const std::string& name, const std::string& value);
  int GET(const DataCallback& sink) { return sendRequest("GET", nullptr, 0, sink); }
  int sendRequest(const char* method, const uint8_t* body, size_t len, const DataCallback& sink);
  void setReply(const Reply& response) { reply = &response; }
  const Headers& getHeaders() const { return reply->headers; }
  std::string getHeader(const std::string& name) const;

 private:
  const Reply* reply = nullptr;
};
}  // namespace freeink
