#pragma once
#include <HalMemory.h>
#include <KOReaderCredentialStore.h>

#include <cassert>
#include <cstring>
#include <functional>
#include <string>

namespace probe {
inline size_t chunk;
inline bool complete, overflow, beginOk;
inline int code;
inline std::string response;
enum class Request { Auth, Create, Pull, Push, Clip, Extension };
inline Request request;
inline unsigned fields;
inline const char* expected[] = {"X-Test",     "Authorization", "Accept",      "x-auth-user",
                                 "x-auth-key", "Authorization", "Content-Type"};
inline unsigned order[7];
inline size_t count;
inline void expect(Request kind) {
  request = kind;
  fields = count = 0;
  order[count++] = 0;
  order[count++] = 1;
  const bool ko = kind != Request::Extension && kind != Request::Clip;
  if (ko) order[count++] = 2;
  if (kind != Request::Create) {
    order[count++] = 3;
    order[count++] = 4;
    if (ko) order[count++] = 5;
  }
  if (kind != Request::Auth && kind != Request::Pull) order[count++] = 6;
}
}  // namespace probe
namespace freeink {
class SecureHttpClient {
 public:
  void setInsecure() { probe::mark('I', 0); }
  bool begin(const std::string& url) {
    probe::mark('U', url.size());
    return probe::beginOk;
  }
  void addHeader(const std::string& name, const std::string& value) {
    using namespace probe;
    assert(fields < count);
    auto index = order[fields++];
    assert(name == expected[index]);
    if (index < 2) assert(value == syncCredentials.customHeaders[index].value);
    if (index == 3) assert(value == syncCredentials.getUsername());
    if (index == 4) assert(value == syncCredentials.getMd5Password());
    if (index == 5) assert(value == syncCredentials.getBasicAuthorization());
    mark('h', value.size());
  }
  int GET() {
    probe::mark('G', 0);
    return probe::code;
  }
  int sendRequest(const char* method, const std::string& body) {
    probe::mark(!std::strcmp(method, "POST") ? 'P' : 'W', body.size());
    return probe::code;
  }
  int sendRequest(const char* method, const uint8_t*, size_t n, std::function<bool(const uint8_t*, size_t)> sink) {
    probe::mark(!std::strcmp(method, "GET") ? 'G' : 'W', n);
    static uint8_t incoming[32768];
    probe::overflow = !sink(incoming, probe::chunk);
    return probe::code;
  }
  bool responseComplete() { return probe::complete; }
  const std::string& getString() {
    probe::mark('R', probe::response.size());
    return probe::response;
  }
  void end() { probe::mark('E', 0); }
};
}  // namespace freeink
