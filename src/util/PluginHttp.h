#pragma once

#include <WString.h>
#include <xp_plugin.h>

#include <functional>
#include <string>
#include <utility>
#include <vector>

namespace freeink {
class SecureHttpClient;
}

// The catalog and web relay lend their SDK request arguments through send.
namespace pluginhttp {
using Headers = std::vector<std::pair<std::string, std::string>>;
std::string escapeUrl(const std::string& url);

// Synchronous exchange scratch owned by the Rust catalog and outbox drivers.
bool prepareExchange(void* storage, const std::string& url, const std::string& method, const std::string& body,
                     const Headers& headers, const char* dest, const std::function<bool()>& abort, XpPluginSpan path,
                     XpPluginTransport& ops, freeink::SecureHttpClient* session = nullptr);
// The same exchange with the caller's response limit (the Rust plugin catalog).
bool prepareRequest(void* storage, const std::string& url, const std::string& method, const std::string& body,
                    const Headers& headers, size_t limit, const char* dest, const std::function<bool()>& abort,
                    XpPluginSpan path, XpPluginTransport& ops, freeink::SecureHttpClient* session);
void releaseExchange(void* storage);

// --- bounded transport ---
// `session` is an optional caller-owned TLS session reused across requests
// (repeated handshakes permanently fragment the heap); pass nullptr to use a
// per-call stack client.

// A request with nothing buffered: onStart gets the status, the headers and the
// body length (-1 if unknown) once, before the first body bytes; onData gets
// each piece as it arrives. Either returning false stops the request. Returns
// the status, or -1 if the request failed or onStart refused it. `complete` is
// false if the body was cut short or a callback stopped it.
using StreamStart = std::function<bool(int status, const Headers& headers, long contentLength)>;
using StreamData = std::function<bool(const uint8_t* data, size_t len)>;
int requestStream(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                  const std::string& body, const Headers& headers, const StreamStart& onStart, const StreamData& onData,
                  bool& complete, const std::function<bool()>& shouldAbort = nullptr);
// The calling Rust session already holds the radio guard.
int requestStreamAwake(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                       const std::string& body, const Headers& headers, const StreamStart& onStart,
                       const StreamData& onData, bool& complete, const std::function<bool()>& shouldAbort = nullptr);

// Match the Rust Exchange slot. Host libc++ can require 16 bytes for the abort callback.
#ifdef ARDUINO
inline constexpr size_t kSlotAlign = 8;
#else
inline constexpr size_t kSlotAlign = 16;
#endif
}  // namespace pluginhttp
