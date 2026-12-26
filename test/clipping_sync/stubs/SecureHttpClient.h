#pragma once
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <string>
#include <utility>
#include <vector>

#include "BuildScratch.h"
#ifdef XP_NOTES_WIRE
#include "notes/Loopback.h"
#endif

namespace fake {
using Headers = std::vector<std::pair<std::string, std::string>>;
inline std::vector<Headers> headers;  // One entry per begin(), in request order.
inline std::vector<std::string> uploads;
inline std::vector<std::string> urls;
inline std::string remoteResponse;
inline int requests = 0;
inline int failHttpAt = -1;
inline bool incomplete = false;
inline void (*onRequest)() = nullptr;
}  // namespace fake
namespace freeink {
class SecureHttpClient {
 public:
  void setInsecure() {}
  bool begin(const std::string& url) {
    url_ = url;
    fake::urls.push_back(url);
    fake::headers.emplace_back();
    return true;
  }
  void addHeader(const std::string& name, const std::string& value) { fake::headers.back().emplace_back(name, value); }
  template <typename Sink>
  int sendRequest(const char* method, const uint8_t* data, size_t length, Sink sink) {
    if (fake::onRequest) fake::onRequest();
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
    // The transfer must hold the exclusive scratch claim until its response is parsed.
    auto* loan = buildscratch::claim(32768);
    assert(bool(loan) == fake::syncBufferAllocated);
    buildscratch::release(loan);
#endif
#ifdef XP_NOTES_WIRE
    if (url_.starts_with("http://127.0.0.1:"))
      return loopback::request(url_, fake::headers.back(), method, data, length, sink, complete_);
#endif
    if (fake::requests++ == fake::failHttpAt) return 500;
    const bool upload = std::string(method) == "PUT";
    if (upload) fake::uploads.emplace_back(reinterpret_cast<const char*>(data), length);
    const std::string response = upload                                        ? "{\"accepted\":1}"
                                 : url_.find("?cursor=0") != std::string::npos ? "{\"sync_version\":2}"
                                                                               : fake::remoteResponse;
    complete_ = !fake::incomplete;
    for (size_t offset = 0; offset < response.size(); offset += 97) {
      const size_t chunk = std::min<size_t>(97, response.size() - offset);
      if (!sink(reinterpret_cast<const uint8_t*>(response.data() + offset), chunk)) {
        complete_ = false;
        break;
      }
    }
    return 200;
  }
  bool responseComplete() const { return complete_; }

 private:
  std::string url_;
  bool complete_ = false;
};
}  // namespace freeink
