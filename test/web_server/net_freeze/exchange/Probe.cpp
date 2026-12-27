// Public, generated request bytes only. Never print request values.
#include <xp_plugin.h>
#define ARDUINO 1
#include <xp_web.h>

#include <algorithm>
#include <cassert>
#include <climits>
#include <cstdio>
#include <cstring>
#include <functional>
#include <optional>
#include <string>
#include <tuple>
#include <vector>

namespace {
struct Script {
  int status = 200, result = 200;
  bool begin = true, connect = true, complete = true, chunked = false, known = true;
  bool reserve = true, concat = true, start = true, data = true, file = true, shortWrite = false;
  size_t length = 5;
  std::vector<size_t> chunks{3, 2};
} script;

void resetTaskWatchdogIfSubscribed() { puts("watchdog"); }
#define LOG_DBG(...) puts("debug")
#define LOG_ERR(...) puts("error")
struct String : std::string {
  bool reserve(size_t n) {
    printf("reserve %zu\n", n);
    return script.reserve;
  }
  bool concat(const char* p, size_t n) {
    printf("concat %zu\n", n);
    if (!script.concat) return false;
    append(p, n);
    return true;
  }
  void remove(size_t n) {
    puts("clear");
    resize(n);
  }
};
struct HalFile {
  ~HalFile() { puts("file close"); }
  size_t write(const uint8_t*, size_t n) {
    printf("file write %zu\n", n);
    return script.shortWrite ? n - 1 : n;
  }
  void flush() { puts("flush"); }
};
struct Card {
  bool openFileForWrite(const char*, const char*, HalFile&) {
    puts("open");
    return script.file;
  }
  void remove(const char*) { puts("remove"); }
  void ensureDirectoryExists(const char*) { puts("directory"); }
} Storage;
}  // namespace

namespace pluginhttp {
using Headers = std::vector<std::pair<std::string, std::string>>;
struct Request {
  std::function<bool()> abort;
  void prepare(void*, XpPluginSpan, const char*, XpPluginSpan, size_t, const char*, XpPluginTransport*) {
    puts("prepared");
  }
};
using StreamStart = std::function<bool(int, const Headers&, long)>;
using StreamData = std::function<bool(const uint8_t*, size_t)>;
std::string escapeUrl(const std::string&);
}  // namespace pluginhttp
namespace freeink {
struct SecureHttpClient {
  using AbortCallback = std::function<bool()>;
  ~SecureHttpClient() { puts("client close"); }
  void setUserAgent(const char* agent) {
    assert(std::string(agent) == "CrossPoint");
    puts("agent");
  }
  void setInsecure() { puts("mode"); }
  void setTimeout(int t) { printf("timeout %d\n", t); }
  bool begin(const std::string& url) {
    assert(url == "https://example.test/a%20b%21" || url == "https://example.test/a b%21");
    puts("begin");
    return script.begin;
  }
  bool connect(const AbortCallback& poll) {
    puts("connect");
    return !(poll && poll()) && script.connect;
  }
  void addHeader(const std::string& k, const std::string& v) {
    assert(k == "X-Test" && (v == "a" || v == "b"));
    printf("header %d\n", v == "a" ? 1 : 2);
  }
  bool hasContentLength() const { return script.known; }
  size_t getContentLength() const { return script.length; }
  std::string getHeader(const char*) const { return script.chunked ? "chunked" : ""; }
  const pluginhttp::Headers& getHeaders() const {
    static const pluginhttp::Headers headers{{"X-Test", "a"}, {"X-Test", "b"}};
    return headers;
  }
  int getStatus() const { return script.status; }
  bool responseComplete() const {
    puts("complete");
    return script.complete;
  }
  int sendRequest(const char* method, const uint8_t* p, size_t n,
                  const std::function<bool(const uint8_t*, size_t)>& accept, const AbortCallback& poll) {
    assert(std::string(method) == "POST" && n == 3 && !memcmp(p, "abc", 3));
    puts("send");
    static const uint8_t data[513]{};
    for (auto len : script.chunks) {
      if (poll && poll()) return -1;
      printf("read %zu\n", len);
      if (!accept(data, len)) {
        puts("stop");
        break;
      }
    }
    return script.result;
  }
};
struct FetchOptions {
  size_t startOffset;
};
struct FetchSink {
  std::function<bool(const uint8_t*, size_t)> write;
  std::function<bool()> rewind;
};
struct FetchResult {
  int status;
  size_t total;
  bool complete;
};
template <class Configure, class Poll>
FetchResult fetchResumable(const std::string&, FetchOptions options, Configure configure, FetchSink& sink, Poll poll) {
  printf("resume %zu\n", options.startOffset);
  SecureHttpClient http;
  configure(http, true);
  configure(http, false);
  poll();
  const uint8_t b = 42;
  return {206, 1, sink.rewind() && sink.write(&b, 1)};
}
}  // namespace freeink

static uint32_t tick;
uint32_t xp_event_now() {
  printf("tick %u\n", tick);
  return tick;
}
#include "live.inc"
namespace web {

namespace {
bool push(XpRelaySink*, const XpRelayHead* head, XpWebText bytes) {
  if (head) {
    assert(head->minor == 1 && head->count == 2 && bytes.len == 0);
    for (size_t i = 0; i < 2; ++i) {
      const auto h = xp_web_relay_header(head->headers, i);
      assert(h.name.len == 6 && h.value.len == 1 && h.value.data[0] == 'a' + i);
    }
    printf("head %d %d\n", head->status, head->length);
    return script.start;
  }
  printf("data %zu\n", bytes.len);
  return script.data;
}
bool receive(size_t size, size_t n, size_t limit, size_t* reserve) {
  printf("receive %zu %zu\n", size, n);
  if (size > limit || n > limit - size) return false;
  *reserve = std::max(*reserve, size + n);
  return true;
}
void exchange(Tls& tls, bool file, bool abort) {
  String text;
  std::function<bool()> cancel = [abort] {
    puts("check");
    return abort;
  };
  pluginhttp::Exchange ex{nullptr, tls.url, tls.method.c_str(),     ::span(tls.body), tls.headers,
                          5,       cancel,  file ? nullptr : &text, nullptr,          file ? "fixture" : nullptr};
  XpPluginResponse response{};
  const bool sent = ex.send(&ex, receive, &response);
  const bool failed = response.failed || !response.complete || response.status < 0;
  ex.close(&ex, sent && failed ? &response : nullptr);
  printf("exchange %d %d %d\n", sent, failed, response.status);
}
void fetch(Tls& tls, bool resume) {
  const XpWebFetchSink sink{[](void*, XpWebText bytes) {
                              printf("write %zu\n", bytes.len);
                              return script.data;
                            },
                            [](void*) {
                              puts("rewind");
                              return true;
                            },
                            [](void*) {
                              puts("poll");
                              return false;
                            },
                            60000, "CrossPoint"};
  auto r = xp_web_fetch_run(&tls, 4, tls.method.c_str(), span(tls.body), nullptr, &sink, resume);
  printf("fetch %d %zu %d %zu\n", r.status, r.total, r.complete, r.error_body.len);
}
}  // namespace
}  // namespace web
int main() {
  using namespace web;
  for (uint32_t limit : {0u, 4u}) {
    for (tick = 1; tick <= 2; ++tick) {
      pluginhttp::Request request;
      bool ready = pluginhttp::xp_event_prepare(&request, {}, "POST", {}, nullptr, UINT32_MAX - 1, limit, nullptr);
      printf("ready %d\n", ready);
      if (ready && request.abort) {
        ++tick;
        printf("expired %d\n", request.abort());
        --tick;
      }
    }
  }
  for (int i = 0; i < 18; ++i) {
    script = {};
    switch (i) {
      case 1:
        script.begin = false;
        break;
      case 2:
        script.connect = false;
        break;
      case 3:
        script.chunks.clear();
        break;
      case 4:
        script.chunks = {2};
        script.complete = false;
        break;
      case 5:
        script.start = false;
        break;
      case 6:
        script.data = false;
        break;
      case 7:
        script.known = false;
        break;
      case 8:
        script.chunked = true;
        break;
      case 9:
        script.result = -1;
        break;
      case 10:
        script.reserve = false;
        break;
      case 11:
        script.concat = false;
        break;
      case 12:
        script.file = false;
        break;
      case 13:
        script.shortWrite = true;
        break;
      case 14:
        script.length = 6;
        break;
      default:
        if (i >= 15) {
          script.status = script.result = 400;
          script.chunks = {size_t(i + 496)};
        }
        break;
    }
    Tls tls;
    tls.url = "https://example.test/a b%21";
    tls.method = "POST";
    tls.body = "abc";
    tls.headers = {{"X-Test", "a"}, {"X-Test", "b"}};
    printf("case %d\n", i);
    printf("relay %d\n", xp_web_relay_stream(&tls, 1, nullptr, push));
    exchange(tls, false, false);
    exchange(tls, true, false);
    if (!i) exchange(tls, false, true);
    if (i == 11) script.status = script.result = 400;
    fetch(tls, false);
    if (i == 0 || i == 2) fetch(tls, true);
  }
}
