#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <Logging.h>
#include <OpdsImplicitAuth.h>
#include <ResumableFetch.h>
#include <xp_clippings.h>
#include <xp_sync_exchange.h>
#include <xp_web.h>

#include <csignal>
#include <iostream>

#include "../plugin_catalog/ShippingRequest.h"
#include "network/HttpDownloader.h"
#include "network/OpdsHttpTransport.h"

// The HTTP-only probe has no SyncEngine. Its previous exchange had no diagnostic sink.
extern "C" void xp_exchange_log(uint8_t, int) {}
extern "C" size_t xp_test_sync_transfer(XpSyncSpan, XpSyncSpan, XpSyncSpan, uint8_t*, size_t*);
namespace {
#include "Clip.inc"
bool clipping(freeink::SecureHttpClient& http, const std::string& url, bool upload, std::string& response) {
  char data[BUFFER_SIZE]{};
  size_t received = 0;
  XpClippingRecord row{};
  memset(row.id, 'a', 64);
  auto length = upload ? xp_clipping_json_upload(reinterpret_cast<uint8_t*>(data), BUFFER_SIZE - 1, &row, {}, true) : 0;
  if (upload && !length) abort();
  bool ok = request(http, url, data, received, length);
  response.assign(data, received);
  return ok && (!upload || xp_clipping_json_ack(span(data, received), true));
}

}  // namespace
int cryptoProbe();

// Compile the real /api/fetch request callbacks with an in-memory sink.
namespace web {
struct WebFetchBridge {
  std::string url;
  pluginhttp::Headers headers;
  String errorBody;
};
static WebFetchBridge& fetch(void* ctx) { return *static_cast<WebFetchBridge*>(ctx); }
static XpWebText span(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
static void resetTaskWatchdogIfSubscribed() {}
#include "Fetch.inc"
}  // namespace web

int main(int argc, char** argv) {
  if (argc == 2 && std::string(argv[1]) == "crypto") return cryptoProbe();
  if (argc != 4 && argc != 5) return 2;
  accelerateTimeout = argc == 5;
  signal(SIGPIPE, SIG_IGN);
  loopbackPort = std::stoi(argv[1]);
  const std::string kind = argv[2], url = argv[3];
  std::string body;
  const auto sink = [&](const uint8_t* p, size_t n) {
    body.append(reinterpret_cast<const char*>(p), n);
    return true;
  };
  const pluginhttp::Headers headers{{"X-Test", "public"}};
  if (kind.starts_with("ko") || kind.starts_with("sync") || kind.starts_with("clip")) {
    KOREADER_STORE.setServerUrl("https://reader.test");
    KOREADER_STORE.setCredentials("user", "fixture");
    KOREADER_STORE.setCustomHeader(0, "X-Test", "public");
  }
  if (kind == "sync-auth") KOREADER_STORE.setCustomHeader(1, "Authorization", "Bearer example");
  if (kind.starts_with("ko")) {
    KOReaderProgress p{};
    p.document = "abcd";
    p.progress = "/body/p";
    p.percentage = 0.5;
    int error;
    if (kind == "ko-rich") {
      KOREADER_STORE.setServerType(KOReaderServerType::OTHER);
      p.metadata.emplace();
      p.metadata->title = "Sample";
      p.metadata->filename = "sample.epub";
      p.metadata->authors = "Public";
      p.position.emplace();
      p.position->xpath = p.progress;
    }
    if (kind == "ko-auth")
      error = KOReaderSyncClient::authenticate();
    else if (kind == "ko-create")
      error = KOReaderSyncClient::createUser();
    else if (kind == "ko-get")
      error = KOReaderSyncClient::getProgress("abcd", p);
    else
      error = KOReaderSyncClient::updateProgress(p);
    std::cout << "error=" << error << " status=" << KOReaderSyncClient::lastHttpCode;
    if (!error && kind == "ko-get") body = p.progress;
  } else if (kind.starts_with("sync")) {
    auto span = [](const std::string& s) { return XpSyncSpan{reinterpret_cast<const uint8_t*>(s.data()), s.size()}; };
    std::string probe;
    const char* data = "";
    if (kind == "sync-pair") probe = url + "?cursor=0&limit=1";
    if (kind == "sync-put" || kind == "sync-pair")
      data = R"({"items":[{"id":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","deleted":1}]})";
    if (kind == "sync-session")
      data =
          R"({"device_id":"crosspoint-reader","items":[{"session_id":"1700000000-020000000001","document":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","started_at":1700000000,"ended_at":1700000060,"seconds":60,"utc_offset_minutes":0}],"device_time":1700000100})";
    size_t first = 0;
    body.resize(32768);
    auto received =
        xp_test_sync_transfer(span(url), span(probe), span(data), reinterpret_cast<uint8_t*>(body.data()), &first);
    body.resize(received);
    if (!probe.empty()) std::cout << "first=" << first << " ";
    std::cout << "received=" << received;
  } else if (kind.starts_with("clip")) {
    freeink::SecureHttpClient http;
    http.setInsecure();
    if (kind == "clip-pair")
      std::cout << "first=" << clipping(http, url + "?cursor=0&limit=1&format=reader", false, body) << " ";
    std::cout << "ok=" << clipping(http, url, kind != "clip-get", body);
  } else if (kind == "implicit") {
    std::cout << "ok=" << opdsImplicitAuthenticate(url, "user", "fixture", body);
  } else if (kind.starts_with("opds")) {
    freeink::opds::HttpAuth auth;
    auth.headers = headers;
    const char* accept = nullptr;
    if (kind == "opds-basic") {
      auth.username = "user";
      auth.password = "fixture";
      accept = "application/opds+json,application/atom+xml;q=0.9,*/*;q=0.8";
    } else if (kind == "opds-license") {
      auth.bearer = "sample";
    } else if (kind == "opds-bearer") {
      auth.bearer = "sample";
      accept = "application/opds-publication+json,application/opds+json";
    }
    auto r = OpdsHttpTransport{}.get(url, auth, accept, accept ? "en" : nullptr, kind == "opds-probe", sink);
    std::cout << "ok=" << r.ok << " status=" << r.status << " redirected=" << r.redirected
              << " challenge=" << r.wwwAuthenticate;
  } else if (kind == "ota") {
    std::cout << "ok=" << HttpDownloader::fetchUrl(url, sink) << " status=" << HttpDownloader::lastStatus();
  } else if (kind == "form" || kind == "refresh" || kind == "unlock" || kind == "enroll") {
    int status = 0;
    std::string data = "grant_type=password&username=user&password=fixture";
    if (kind == "refresh") data = "grant_type=refresh_token&refresh_token=sample";
    if (kind == "unlock") data = R"({"device_id":"example","user_key":"","license":{}})";
    if (kind == "enroll") data = R"({"release_key":"","pubkey":""})";
    std::cout << "ok=" << HttpDownloader::postForm(url, data, body, &status) << " status=" << status;
  } else if (kind.starts_with("fault-")) {
    files["out"] = "old";
    cancelDownload = kind == "fault-start";
    stopAfterWrite = kind == "fault-write";
    stopInHeader = kind == "fault-header";
    splitReads = kind == "fault-split" || kind == "fault-body";
    failReplace = kind == "fault-replace";
    auto progress = [&](size_t, size_t) {
      if (kind == "fault-body" || kind == "fault-retry") cancelDownload = true;
    };
    auto code = HttpDownloader::downloadToFile(url, "out", progress, &cancelDownload);
    std::cout << "code=" << code << " part=" << files.contains("out.part") << " gaps=" << readGaps;
    body = files.at("out");
  } else if (kind == "file" || kind == "book" || kind == "font" || kind == "fulfill" || kind == "plugin-file") {
    int code;
    if (kind == "fulfill")
      code = HttpDownloader::postToFile(url, "{}", "application/vnd.readium.lcp.license.v1.0+json", "out");
    else if (kind == "book")
      code = HttpDownloader::downloadToFile(url, "out", nullptr, nullptr, "user", "fixture", headers);
    else if (kind == "plugin-file")
      code = HttpDownloader::downloadToFile(url, "out", nullptr, nullptr, "", "", headers);
    else
      code = HttpDownloader::downloadToFile(url, "out", nullptr, nullptr, "", "", {}, kind == "font");
    std::cout << "code=" << code << " saved=" << files.contains("out");
    body = files["out"];
  } else if (kind == "catalog" || kind == "event" || kind == "browse" || kind == "details" || kind == "index" ||
             kind == "mint" || kind == "event-file" || kind == "session" || kind == "session-post") {
    freeink::SecureHttpClient session;
    if (kind == "mint") {
      alignas(8) uintptr_t storage[XP_PLUGIN_EXCHANGE_WORDS];
      XpPluginTransport ops;
      const std::string method = "POST", data = "{}";
      const std::function<bool()> abort;
      const XpPluginSpan path{reinterpret_cast<const uint8_t*>("token"), 5};
      pluginhttp::Value token;
      if (!pluginhttp::prepareExchange(storage, url, method, data, headers, nullptr, abort, path, ops, &session))
        return 1;
      if (xp_plugin_exchange(ops.leaves, ops.ctx, ops.send, ops.close, ops.token_path, &token.view) >= 0) {
        std::string scratch;
        body = token.stringView(scratch);
      }
      pluginhttp::releaseExchange(storage);
      std::cout << "ok=" << !body.empty();
    } else if (kind == "details" || kind == "index" || kind.starts_with("session")) {
      String out;
      if (kind.starts_with("session"))
        std::cout << "first=" << shipping::request(&session, url, "GET", "", headers, out, 16384) << " ";
      std::cout << "status="
                << shipping::request(&session, kind.starts_with("session") ? url + "/next" : url,
                                     kind == "session-post" ? "POST" : "GET", kind == "session-post" ? "{}" : "",
                                     kind == "details" ? pluginhttp::Headers{} : headers, out,
                                     (kind == "details" ? 24 : 16) * 1024);
      body = out;
    } else if (kind == "browse" || kind == "event-file") {
      std::cout << "status="
                << shipping::requestToFile(kind == "event-file" ? nullptr : &session, url, "GET", "", headers, "out",
                                           1024 * 1024);
      body = files["out"];
    } else {
      String out;
      int code = shipping::request(kind == "event" ? nullptr : &session, url, "POST", "{}", headers, out,
                                   (kind == "event" ? 8 : 48) * 1024);
      body = out;
      std::cout << "status=" << code;
    }
  } else if (kind == "relay") {
    bool complete = false;
    auto start = [](int, const auto&, long n) { return n <= 65536; };
    int code = pluginhttp::requestStream(
        nullptr, url, "POST", "{}", headers, start,
        [&](auto p, size_t n) { return n <= 65536 - body.size() && sink(p, n); }, complete);
    std::cout << "status=" << code << " complete=" << complete;
  } else if (kind == "fetch" || kind == "fetch-post" || kind == "fetch-offset") {
    web::WebFetchBridge bridge{url, headers};
    XpWebFetchSink target{
        [](void* ctx, XpWebText data) {
          static_cast<std::string*>(ctx)->append(reinterpret_cast<const char*>(data.data), data.len);
          return true;
        },
        [](void* ctx) {
          static_cast<std::string*>(ctx)->clear();
          return true;
        },
        [](void*) { return false; },
        [](void* ctx, void* client, bool same) { web::configure(ctx, client, "CrossPoint", 60000, same); }};
    std::string data = kind == "fetch-post" ? "{}" : "";
    if (kind == "fetch-offset") body = "ab";
    auto r = web::run(&bridge, body.size(), data.empty() ? "GET" : "POST", web::span(data), &body, &target);
    std::cout << "status=" << r.status << " complete=" << r.complete << " total=" << r.total
              << " error=" << bridge.errorBody;
  } else if (kind == "sdk" || kind == "reuse") {
    freeink::SecureHttpClient http;
    http.setTimeout(4000);
    http.setInsecure();
    http.setReserveFullRecord(true);
    http.begin(url);
    if (kind == "reuse") {
      std::cout << "first=" << http.GET(sink) << " ";
      http.begin(url + "/next");
    }
    std::cout << "status=" << http.GET(sink) << " complete=" << http.responseComplete()
              << " known=" << http.hasContentLength() << " length=" << http.getContentLength();
  } else
    return 2;
  std::cout << "\n" << body;
}

// The host Rust archive uses panic=abort. Some compiler_builtins objects still reference this symbol.
extern "C" __attribute__((weak)) void rust_eh_personality() { std::abort(); }
