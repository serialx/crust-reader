#include <HalStorage.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <xp_plugin.h>
#include <xp_web.h>

#include <algorithm>
#include <cctype>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <tuple>

#include "PluginHttp.h"
#include "network/WifiPowerSaveGuard.h"

namespace {
XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }

// Resolves the caller's reused TLS session (or `tmp`) into a configured,
// connected client, or nullptr on failure.
freeink::SecureHttpClient* openClient(freeink::SecureHttpClient* session, freeink::SecureHttpClient& tmp,
                                      const std::string& url, const pluginhttp::Headers& headers,
                                      const std::function<bool()>& shouldAbort = nullptr) {
  freeink::SecureHttpClient& http = session ? *session : tmp;
  http.setUserAgent("CrossPoint");
  // Same trust posture as every other SecureNet consumer: no CA bundle ships
  // with the transport, so verification is skipped; traffic stays encrypted.
  http.setInsecure();
  http.setTimeout(30000);
  {
    const std::string escaped = pluginhttp::escapeUrl(url);
    if (!http.begin(escaped.empty() ? url : escaped)) return nullptr;
  }
  if (!http.connect(shouldAbort)) return nullptr;
  for (const auto& h : headers) http.addHeader(h.first, h.second);
  return &http;
}
// A chunked body's Content-Length, if any, is not its size.
bool hasKnownLength(const freeink::SecureHttpClient& http) {
  return http.hasContentLength() && http.getHeader("transfer-encoding").empty();
}
}  // namespace

namespace pluginhttp {

std::string escapeUrl(const std::string& url) {
  const auto kept = [](unsigned char c) { return c > 0x20 && c < 0x7F; };
  const auto escaped = std::count_if(url.begin(), url.end(), [&](unsigned char c) { return !kept(c); });
  if (escaped == 0) return {};
  constexpr char HEX_DIGITS[] = "0123456789ABCDEF";
  std::string out;
  out.reserve(url.size() + 2 * escaped);
  for (const unsigned char c : url) {
    if (kept(c)) {
      out += static_cast<char>(c);
    } else {
      out += '%';
      out += HEX_DIGITS[c >> 4];
      out += HEX_DIGITS[c & 0x0F];
    }
  }
  return out;
}

namespace {
struct ResponseSink {
  freeink::SecureHttpClient& http;
  String& out;
  size_t limit;
  XpPluginReceive receive;
  size_t reserved = 0;
  bool overflow = false;
  bool operator()(const uint8_t* data, size_t len) {
    if (!out.length() && hasKnownLength(http)) reserved = http.getContentLength();
    overflow = reserved > limit || !receive(out.length(), len, limit, &reserved) || !out.reserve(reserved) ||
               !out.concat(reinterpret_cast<const char*>(data), len);
    return !overflow;
  }
};

struct FileSink {
  HalFile& file;
  size_t limit;
  XpPluginReceive receive;
  size_t written = 0;
  bool ok = true;
  bool operator()(const uint8_t* data, size_t len) {
    size_t reserved = 0;
    if (!receive(written, len, limit, &reserved) || file.write(data, len) != len) {
      ok = false;
      return false;
    }
    written += len;
    return true;
  }
};

struct Exchange {
  freeink::SecureHttpClient* session;
  const std::string& url;
  const char* method;
  XpPluginSpan body;
  const Headers& headers;
  size_t limit;
  const std::function<bool()>& shouldAbort;
  String* out;
  Headers* responseHeaders;
  const char* destPath;

  std::optional<freeink::SecureHttpClient> tmp{};
  freeink::SecureHttpClient* http = nullptr;

  static bool send(void* ctx, XpPluginReceive receive, XpPluginResponse* response) {
    auto& r = *static_cast<Exchange*>(ctx);
    r.http = openClient(r.session, r.tmp.emplace(), r.url, r.headers, r.shouldAbort);
    if (!r.http || (r.shouldAbort && r.shouldAbort())) return false;

    if (r.out) {
      r.out->remove(0);
      ResponseSink sink{*r.http, *r.out, r.limit, receive};
      response->status = r.http->sendRequest(r.method, r.body.data, r.body.len, std::ref(sink), r.shouldAbort);
      response->failed = sink.overflow;
      if (r.responseHeaders) *r.responseHeaders = r.http->getHeaders();
      response->body = {reinterpret_cast<const uint8_t*>(r.out->c_str()), r.out->length()};
    } else {
      HalFile file;
      if (!Storage.openFileForWrite("PHTP", r.destPath, file)) return false;
      FileSink sink{file, r.limit, receive};
      response->status = r.http->sendRequest(r.method, r.body.data, r.body.len, std::ref(sink), r.shouldAbort);
      response->failed = !sink.ok;
      file.flush();
    }
    response->complete = r.http->responseComplete();
    return true;
  }

  static void close(void* ctx, const XpPluginResponse* failure) {
    auto& r = *static_cast<Exchange*>(ctx);
    if (failure) {
      if (r.out) {
        LOG_ERR("PHTP", "API request failed: status=%d overflow=%d complete=%d %s", failure->status, failure->failed,
                r.http->responseComplete(), r.url.c_str());
      } else {
        LOG_ERR("PHTP", "API request (to file) failed: status=%d writeOk=%d complete=%d %s", failure->status,
                !failure->failed, r.http->responseComplete(), r.url.c_str());
        Storage.remove(r.destPath);
      }
    }
    r.tmp.reset();
  }
};

struct BufferedExchange {
  String response;
  Exchange exchange;
};
}  // namespace

bool prepareRequest(void* storage, const std::string& url, const std::string& method, const std::string& body,
                    const Headers& headers, const size_t limit, const char* dest, const std::function<bool()>& abort,
                    XpPluginSpan path, XpPluginTransport& ops, freeink::SecureHttpClient* session) {
  static_assert(sizeof(BufferedExchange) <= XP_PLUGIN_EXCHANGE_WORDS * sizeof(void*) && alignof(BufferedExchange) <= 8);
  if (abort && abort()) return false;
  auto& context = *new (storage) BufferedExchange(
      BufferedExchange{{}, {session, url, method.c_str(), span(body), headers, limit, abort, nullptr, nullptr, dest}});
  if (!dest) context.exchange.out = &context.response;
  ops = {&httptransfer::leaves(), &context.exchange, Exchange::send, Exchange::close, path};
  return true;
}

bool prepareExchange(void* storage, const std::string& url, const std::string& method, const std::string& body,
                     const Headers& headers, const char* dest, const std::function<bool()>& abort, XpPluginSpan path,
                     XpPluginTransport& ops, freeink::SecureHttpClient* session) {
  return prepareRequest(storage, url, method, body, headers, dest ? 1024u * 1024 : 8u * 1024, dest, abort, path, ops,
                        session);
}

void releaseExchange(void* storage) { static_cast<BufferedExchange*>(storage)->~BufferedExchange(); }

namespace {
// The SDK borrows this object through sendRequest. Start exactly once,
// before the first body block or after a successful empty response.
struct Stream {
  freeink::SecureHttpClient& http;
#ifdef ARDUINO
  uint8_t minor;
  XpRelaySink* sink;
  XpRelayPush push;
#else
  const StreamStart& onStart;
  const StreamData& onData;
#endif
  bool started = false;
  bool stopped = false;

  bool start() {
    const long length =
        hasKnownLength(http) ? static_cast<long>(std::min<size_t>(http.getContentLength(), LONG_MAX)) : -1;
#ifdef ARDUINO
    const auto& headers = http.getHeaders();
    const XpRelayHead head{http.getStatus(), static_cast<int32_t>(length), &headers, headers.size(), minor};
    started = push(sink, &head, {nullptr, 0});
#else
    started = onStart(http.getStatus(), http.getHeaders(), length);
#endif
    return started;
  }
  bool data(const uint8_t* bytes, size_t len) {
#ifdef ARDUINO
    return push(sink, nullptr, {bytes, len});
#else
    return onData(bytes, len);
#endif
  }
  bool operator()(const uint8_t* bytes, size_t len) {
    if ((started || start()) && data(bytes, len)) return true;
    stopped = true;
    return false;
  }
};
}  // namespace

#ifdef ARDUINO
bool relay(const std::string& url, const std::string& method, const std::string& body, const Headers& headers,
           uint8_t minor, XpRelaySink* sink, XpRelayPush push, const std::function<bool()>& shouldAbort) {
  freeink::SecureHttpClient http;
  if (!openClient(nullptr, http, url, headers, shouldAbort)) return false;
  Stream stream{http, minor, sink, push};
#else
int requestStream(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                  const std::string& body, const Headers& headers, const StreamStart& onStart, const StreamData& onData,
                  bool& complete, const std::function<bool()>& shouldAbort) {
  WifiPowerSaveGuard psGuard;
  return requestStreamAwake(session, url, method, body, headers, onStart, onData, complete, shouldAbort);
}
int requestStreamAwake(freeink::SecureHttpClient* session, const std::string& url, const std::string& method,
                       const std::string& body, const Headers& headers, const StreamStart& onStart,
                       const StreamData& onData, bool& complete, const std::function<bool()>& shouldAbort) {
  complete = false;
  freeink::SecureHttpClient tmp;
  auto* client = openClient(session, tmp, url, headers, shouldAbort);
  if (!client) return -1;
  auto& http = *client;
  Stream stream{http, onStart, onData};
#endif
  const int status = http.sendRequest(method.c_str(), reinterpret_cast<const uint8_t*>(body.data()), body.size(),
                                      std::ref(stream), shouldAbort);
  const bool done = status >= 0 && !stream.stopped && http.responseComplete() && (stream.started || stream.start());
  if (!done) {
    LOG_ERR("PHTP", "Streamed request failed: status=%d started=%d stopped=%d %s", status, stream.started,
            stream.stopped, url.c_str());
  }
#ifdef ARDUINO
  return done;
#else
  complete = done;
  return stream.started ? status : -1;
#endif
}

// Only the SDK's string arguments and response sink live in this adapter.
// The body and destination remain borrowed through the synchronous send.
namespace {
struct Request {
  Headers headers;
  std::string url, method;
  std::function<bool()> abort;
  alignas(BufferedExchange) unsigned char storage[sizeof(BufferedExchange)];
  BufferedExchange* exchange = nullptr;
  // Keep one copy of the SDK setup for catalog and outbox requests.
  [[gnu::noinline]] void prepare(freeink::SecureHttpClient* session, XpPluginSpan target, const char* verb,
                                 XpPluginSpan body, size_t limit, const char* dest, XpPluginTransport* ops) {
    url.assign(reinterpret_cast<const char*>(target.data), target.len);
    exchange =
        new (storage) BufferedExchange{{}, {session, url, verb, body, headers, limit, abort, nullptr, nullptr, dest}};
    if (!dest) exchange->exchange.out = &exchange->response;
    *ops = {&httptransfer::leaves(), &exchange->exchange, Exchange::send, Exchange::close, {}};
  }
  ~Request() {
    if (exchange) exchange->~BufferedExchange();
  }
};
static_assert(sizeof(Request) <= (XP_PLUGIN_EXCHANGE_WORDS + 28) * sizeof(uintptr_t) && alignof(Request) <= kSlotAlign);
}  // namespace
extern "C" {
void xp_event_request(void* storage, size_t count) {
  auto& r = *new (storage) Request;
  r.headers.reserve(count);
}
void xp_event_header(void* storage, XpPluginSpan key, XpPluginSpan value) {
  auto& r = *static_cast<Request*>(storage);
  r.headers.emplace_back(std::piecewise_construct,
                         std::forward_as_tuple(reinterpret_cast<const char*>(key.data), key.len),
                         std::forward_as_tuple(reinterpret_cast<const char*>(value.data), value.len));
}
bool xp_event_prepare(void* storage, XpPluginSpan url, const char* method, XpPluginSpan body, const char* dest,
                      uint32_t start, uint32_t limit, XpPluginTransport* ops) {
  auto& r = *static_cast<Request*>(storage);
  if (limit) {
    r.abort = [start, limit] { return static_cast<uint32_t>(xp_event_now() - start) >= limit; };
    if (r.abort()) return false;
  }
  r.prepare(nullptr, url, method, body, dest ? 1024u * 1024 : 8u * 1024, dest, ops);
  return true;
}
void xp_plugin_catalog_prepare(void* storage, void* session, XpPluginSpan url, XpPluginSpan method, XpPluginSpan body,
                               size_t limit, const char* dest, XpPluginTransport* ops) {
  auto& r = *static_cast<Request*>(storage);
  r.method.assign(reinterpret_cast<const char*>(method.data), method.len);
  r.prepare(static_cast<freeink::SecureHttpClient*>(session), url, r.method.c_str(), body, limit, dest, ops);
}
void xp_event_release(void* storage) { std::destroy_at(static_cast<Request*>(storage)); }
}
}  // namespace pluginhttp
