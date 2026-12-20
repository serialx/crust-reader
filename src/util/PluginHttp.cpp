#include "PluginHttp.h"

#include <HalStorage.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <xp_plugin.h>

#include <algorithm>
#include <cctype>
#include <climits>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <optional>

#include "network/WifiPowerSaveGuard.h"

namespace {
XpPluginSpan span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
XpPluginSpan span(const char* s) { return {reinterpret_cast<const uint8_t*>(s), s ? strlen(s) : 0}; }
constexpr size_t MAX_TOKEN_FILE_SIZE = 2 * 1024;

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

Value resolvePath(const Value& node, const std::string& dotted) { return {xp_plugin_resolve(node.view, span(dotted))}; }

std::string variantToString(const Value& value) {
  if (value.kind() == XP_JSON_STRING) return value.text();
  int64_t n;
  return xp_json_slice_integer(value.view, &n) ? std::to_string(n) : std::string{};
}

void substituteAll(std::string& s, const char* key, const std::string& value) {
  const XpPluginString text{&s, [](const void* ctx) { return span(*static_cast<const std::string*>(ctx)); },
                            [](void* ctx, size_t pos, size_t len, XpPluginSpan value) {
                              static_cast<std::string*>(ctx)->replace(
                                  pos, len, reinterpret_cast<const char*>(value.data), value.len);
                            }};
  xp_plugin_substitute(&text, span(key), span(value), &s == &value);
}

XpPluginRequest requestOutput(RequestSpec& out) {
  static const XpPluginRequest targetCallbacks{nullptr,
                                               [](void* p, uint32_t field, XpPluginSpan s) {
                                                 auto& r = *static_cast<RequestSpec*>(p);
                                                 std::string* fields[] = {&r.url, &r.method, &r.body};
                                                 fields[field]->assign(reinterpret_cast<const char*>(s.data), s.len);
                                               },
                                               [](void* p, XpPluginSpan key, XpPluginSpan value) {
                                                 static_cast<RequestSpec*>(p)->headers.emplace_back(
                                                     std::string(reinterpret_cast<const char*>(key.data), key.len),
                                                     std::string(reinterpret_cast<const char*>(value.data), value.len));
                                               },
                                               [](void* p, size_t count) {
                                                 auto& h = static_cast<RequestSpec*>(p)->headers;
                                                 h.clear();
                                                 h.reserve(count);
                                               }};
  auto target = targetCallbacks;
  target.ctx = &out;
  return target;
}

void readRequest(const Value& node, const char* defaultMethod, RequestSpec& out, Headers* lists) {
  static const XpPluginRequest targetCallbacks{nullptr, nullptr,
                                               [](void* p, XpPluginSpan key, XpPluginSpan value) {
                                                 static_cast<Headers*>(p)->emplace_back(
                                                     std::string(reinterpret_cast<const char*>(key.data), key.len),
                                                     std::string(reinterpret_cast<const char*>(value.data), value.len));
                                               },
                                               [](void* p, size_t count) {
                                                 auto& h = *static_cast<Headers*>(p);
                                                 h.clear();
                                                 h.reserve(count);
                                               }};
  auto output = requestOutput(out);
  auto listHeaders = targetCallbacks;
  listHeaders.ctx = lists;
  xp_plugin_read_request(node.view, span(defaultMethod), &output, lists ? &listHeaders : nullptr);
}

std::string urlEncodeQuery(const std::string& s) {
  std::string out;
  out.reserve(s.size() * 3);
  xp_plugin_encode(span(s), &out, [](void* ctx, XpPluginSpan part) {
    static_cast<std::string*>(ctx)->append(reinterpret_cast<const char*>(part.data), part.len);
  });
  return out;
}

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

std::string inPluginDir(const std::string& pluginDir, const char* path) {
  if (!xp_plugin_relative(span(path))) return path ? path : "";
  return pluginDir + "/" + path;
}

const XpPluginFiles files{[](const void* p) { return span(*static_cast<const std::string*>(p)); },
                          [](void* p, size_t n) {
                            auto& buffer = *static_cast<std::string*>(p);
                            buffer = std::string(n, '\0');
                            return reinterpret_cast<uint8_t*>(buffer.data());
                          },
                          [](void* p) { std::string{}.swap(*static_cast<std::string*>(p)); },
                          [](const void* p) {
                            LOG_ERR("PHTP", "Manifest file not allowed: %s",
                                    static_cast<const std::string*>(p)->c_str());
                          },
                          [](void* p, const uint8_t* bytes, size_t len) {
                            static_cast<std::string*>(p)->append(reinterpret_cast<const char*>(bytes), len);
                          },
                          [](void* p, int64_t n) { *static_cast<std::string*>(p) = std::to_string(n); },
                          [](const void* p, XpPluginSpan bytes) -> size_t {
                            String json;
                            if (!json.concat(reinterpret_cast<const char*>(bytes.data), bytes.len)) return 0;
                            return Storage.writeFile(static_cast<const std::string*>(p)->c_str(), json) ? bytes.len : 0;
                          }};

XpPluginSpan readToken(const void* p, void* output) {
  auto& raw = *static_cast<std::string*>(output);
  return Storage.readBoundedFile("PHTP", *static_cast<const std::string*>(p), MAX_TOKEN_FILE_SIZE, raw)
             ? span(raw)
             : XpPluginSpan{};
}

bool authorize(const CatalogCredentials& credentials, const PasswordGrant* grant, const int32_t* previous) {
  struct Context {
    const CatalogCredentials& credentials;
    const PasswordGrant* grant;
    std::optional<RequestSpec> request;
    std::string minted;
    const std::function<bool()> abort;
  } context{credentials, grant, {}, {}, {}};
  std::string buffer;
  const XpPluginInputs input{&files,
                             &buffer,
                             &credentials.tokenFile,
                             span(credentials.tokenPath),
                             &credentials.configFile,
                             &credentials.token};
  static const XpPluginCatalogAuth callbacks{
      .ctx = nullptr,
      .minted = nullptr,
      .read = readToken,
      .clear =
          [](void* p, bool token) {
            auto& c = static_cast<Context*>(p)->credentials;
            if (token)
              c.token.clear();
            else
              c.config.clear();
          },
      .fields = [](void* p, bool, size_t n) -> void* {
        auto& pairs = static_cast<Context*>(p)->credentials.config;
        pairs.reserve(n);
        return &pairs;
      },
      .field = [](void* p, bool key) -> void* {
        auto& pairs = *static_cast<Headers*>(p);
        return key ? &pairs.emplace_back().first : &pairs.back().second;
      },
      .prepare =
          [](void* p, void* storage, XpPluginTransport* transport) {
            auto& c = *static_cast<Context*>(p);
            auto& req = c.request.emplace();
            const auto& grant = *c.grant;
            if (!grant.expand(grant.ctx, req)) return false;
            return prepareExchange(storage, req.url, grant.method, req.body, req.headers, nullptr, c.abort,
                                   span(grant.tokenPath), *transport, grant.session);
          },
      .release =
          [](void* p, void* storage) {
            releaseExchange(storage);
            static_cast<Context*>(p)->request.reset();
          },
      .adopt =
          [](void* p) {
            auto& c = *static_cast<Context*>(p);
            c.credentials.token = std::move(c.minted);
          },
  };
  auto auth = callbacks;
  auth.ctx = &context;
  auth.minted = &context.minted;
  return xp_plugin_catalog_credentials(&input, &auth, grant != nullptr, previous);
}

bool saveTextFile(const char* path, const char* text) {
  String bytes;
  return bytes.concat(text, strlen(text)) && Storage.writeFile(path, bytes);
}

bool saveTokenToFile(const std::string& file, const std::string& path, const std::string& value) {
  std::string buffer;
  return xp_plugin_save_token(&files, &buffer, &file, span(path), span(value)) == XP_PLUGIN_TOKEN_SAVED;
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
  const std::string& method;
  const std::string& body;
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
      response->status = r.http->sendRequest(r.method.c_str(), reinterpret_cast<const uint8_t*>(r.body.data()),
                                             r.body.size(), std::ref(sink), r.shouldAbort);
      response->failed = sink.overflow;
      if (r.responseHeaders) *r.responseHeaders = r.http->getHeaders();
      response->body = {reinterpret_cast<const uint8_t*>(r.out->c_str()), r.out->length()};
    } else {
      HalFile file;
      if (!Storage.openFileForWrite("PHTP", r.destPath, file)) return false;
      FileSink sink{file, r.limit, receive};
      response->status = r.http->sendRequest(r.method.c_str(), reinterpret_cast<const uint8_t*>(r.body.data()),
                                             r.body.size(), std::ref(sink), r.shouldAbort);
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
      BufferedExchange{{}, {session, url, method, body, headers, limit, abort, nullptr, nullptr, dest}});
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
  // The synchronous caller holds the radio guard across this request.
  freeink::SecureHttpClient tmp;
  freeink::SecureHttpClient* httpPtr = openClient(session, tmp, url, headers, shouldAbort);
  if (!httpPtr) return -1;
  freeink::SecureHttpClient& http = *httpPtr;

  bool started = false;
  bool stopped = false;
  const auto start = [&] {
    const long length =
        hasKnownLength(http) ? static_cast<long>(std::min<size_t>(http.getContentLength(), LONG_MAX)) : -1;
    started = onStart(http.getStatus(), http.getHeaders(), length);
    return started;
  };
  const int status = http.sendRequest(
      method.c_str(), reinterpret_cast<const uint8_t*>(body.data()), body.size(),
      [&](const uint8_t* data, size_t len) {
        if ((!started && !start()) || !onData(data, len)) {
          stopped = true;
          return false;
        }
        return true;
      },
      shouldAbort);
  complete = status >= 0 && !stopped && http.responseComplete();
  // An empty body never calls onData, so start here.
  if (complete && !started && !start()) complete = false;
  if (!complete) {
    LOG_ERR("PHTP", "Streamed request failed: status=%d started=%d stopped=%d %s", status, started, stopped,
            url.c_str());
  }
  return started ? status : -1;
}

}  // namespace pluginhttp
