#pragma once
// The plugin catalog's shipping request path for host harnesses. In firmware,
// the request leaf in src/activities/plugins/PluginPhysical.cpp prepares the
// exchange with pluginhttp::prepareRequest (no abort callback), and the Rust
// catalog runs it through xp_plugin_exchange
// (rust/crates/xp-ffi/src/plugin/catalog/device.rs, run). Harnesses call these
// where they called the retired pluginhttp::request and requestToFile.
//
// As with the retired request, a sent buffered response replaces `out`, so a
// harness still sees error bodies. The Rust catalog copies a body only when
// xp_plugin_exchange accepts the response.
#include <cstdint>
#include <functional>
#include <string>

#include "../plugin_policy/legacy/src/util/PluginHttp.h"

namespace shipping {

inline int run(XpPluginTransport& ops, String* out) {
  struct Capture {
    XpPluginTransport* ops;
    String* out;
  } capture{&ops, out};
  const XpPluginSend send = [](void* p, XpPluginReceive receive, XpPluginResponse* response) {
    auto& c = *static_cast<Capture*>(p);
    const bool sent = c.ops->send(c.ops->ctx, receive, response);
    if (sent && c.out) {
      c.out->remove(0);
      c.out->concat(reinterpret_cast<const char*>(response->body.data), response->body.len);
    }
    return sent;
  };
  const XpPluginClose close = [](void* p, const XpPluginResponse* failure) {
    auto& c = *static_cast<Capture*>(p);
    c.ops->close(c.ops->ctx, failure);
  };
  return xp_plugin_exchange(ops.leaves, &capture, send, close, {}, nullptr);
}

inline int exchange(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                    const std::string& body, const pluginhttp::Headers& headers, const size_t limit, const char* dest,
                    String* out) {
  alignas(8) uintptr_t storage[XP_PLUGIN_EXCHANGE_WORDS];
  XpPluginTransport ops;
  static const std::function<bool()> none;
  if (!pluginhttp::prepareRequest(storage, url, method, body, headers, limit, dest, none, {}, ops, session)) return -1;
  const int status = run(ops, out);
  pluginhttp::releaseExchange(storage);
  return status;
}

inline int request(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                   const std::string& body, const pluginhttp::Headers& headers, String& out, const size_t limit) {
  return exchange(session, url, method, body, headers, limit, nullptr, &out);
}

inline int requestToFile(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                         const std::string& body, const pluginhttp::Headers& headers, const char* dest,
                         const size_t limit) {
  return exchange(session, url, method, body, headers, limit, dest, nullptr);
}

}  // namespace shipping
