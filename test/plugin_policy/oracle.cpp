#include <ArduinoJson.h>
#include <CrossPointSettings.h>
#include <HalStorage.h>
#include <SecureHttpClient.h>
#include <components/UITheme.h>

#include <cassert>
#include <fstream>

#include "../plugin_catalog/ShippingRequest.h"
#include "../ui_runtime/popup_app.h"
#include "legacy/src/util/PluginHttp.h"
#include "util/PluginEvents.h"
#include "util/PluginLocations.h"

#ifdef XP_FFI_HOST_FAULT_INJECTION
extern "C" void xp_test_fail_allocation_after(size_t);
extern "C" size_t xp_test_live_allocations();
#endif

extern "C" time_t time(time_t* p) {
  if (p) *p = 1734212345;
  return 1734212345;
}
void file(const std::string& p, const std::string& s) { oracle::files[p] = {s.begin(), s.end()}; }
void response(int status, const std::string& text = "ok", bool complete = true) {
  oracle::Response r;
  r.status = status;
  r.chunks = {text};
  r.complete = complete;
  oracle::responses.push_back(r);
}
void dump() {
  for (const auto& s : oracle::trace) puts(s.c_str());
  for (const auto& [p, b] : oracle::files) {
    printf("FILE %s %zu ", p.c_str(), b.size());
    for (auto c : b) printf("%02x", c);
    puts("");
  }
}
int main(int argc, char** argv) {
  int c = argc > 1 ? atoi(argv[1]) : 0;
#ifdef PLUGIN_JSON_FAULTS
  json_fault::failAt = argc > 2 ? static_cast<size_t>(atoi(argv[2])) : 0;
#endif
  installPopupApp([](XpAppText text) -> XpUiRect {
    GUI.drawPopup(renderer, reinterpret_cast<const char*>(text.data));
    return {};
  });
  oracle::dirs = {"/plugins", "/plugins/demo"};
  const std::string dir = "/plugins/demo", queue = dir + "/events.jsonl";
#ifdef XP_FFI_HOST_FAULT_INJECTION
  if (c == 60) {
    // A successful request can still stall when expanding the long toast.
    file(dir + "/device.json", R"({"events":{"reader.exit":{"request":{"url":"http://127.0.0.1/"},
      "toast":"Delivered book {event.id}"}}})");
    pluginevents::refreshSubscriptions();
    const auto live = xp_test_live_allocations();
    const std::string line = R"({"e":"reader.exit","id":"test-id","vars":{}})"
                             "\n";
    response(200);
    bool refusedAfterSend = false;
    for (unsigned count = 0; count < 128; ++count) {
      oracle::responseIndex = 0;
      oracle::trace.clear();
      file(queue, line);
      xp_test_fail_allocation_after(count);
      pluginevents::drain(&renderer);
      xp_test_fail_allocation_after(SIZE_MAX);
      assert(live == xp_test_live_allocations());
      const auto draws = std::count(oracle::trace.begin(), oracle::trace.end(), "popup Delivered book test-id");
      if (!oracle::files.contains(queue)) {
        assert(refusedAfterSend && oracle::responseIndex == 1 && draws == 1);
        return 0;
      }
      assert(draws == 0);
      const auto& pending = oracle::files.at(queue);
      assert(std::string(pending.begin(), pending.end()) == line);
      if (oracle::responseIndex) refusedAfterSend = true;
    }
    return 1;
  }
  if (c == 59) {
    file(dir + "/device.json", R"({"events":{"reader.exit":{"request":{
      "url":"http://127.0.0.1/{event.id}","headers":{"X-Book":"{event.book}"},"body":"{event.book}"}}}})");
    pluginevents::refreshSubscriptions();
    const auto live = xp_test_live_allocations();
    const std::string line = R"({"e":"reader.exit","id":"test-id","vars":{"book":"long-fixture-name.epub"}})"
                             "\n";
    response(200);
    for (unsigned count = 0; count < 128; ++count) {
      file(queue, line);
      xp_test_fail_allocation_after(count);
      pluginevents::drain(nullptr);
      xp_test_fail_allocation_after(SIZE_MAX);
      assert(live == xp_test_live_allocations());
      if (oracle::responseIndex != 0) {
        assert(count > 0 && !oracle::files.contains(queue));
        return 0;
      }
      const auto& pending = oracle::files.at(queue);
      assert(std::string(pending.begin(), pending.end()) == line);
    }
    return 1;
  }
#endif
  if (c == 57) {
    std::ifstream fixture(argv[2]);
    assert(fixture);
    const std::string manifest{std::istreambuf_iterator<char>(fixture), {}};
    const int variant = atoi(argv[3]);
    file(dir + "/device.json", manifest);
    if (variant & 1) {
      oracle::dirs.insert("/.crosspoint/plugins");
      oracle::dirs.insert("/.crosspoint/plugins/demo");
      if (variant & 2) file("/.crosspoint/plugins/demo/device.json", manifest);
      if (variant & 4) file("/.crosspoint/plugins/demo/.installing", "");
    }
    if (variant & 8) file(dir + "/.installing", "");
    SETTINGS.pluginsEnabled = !(variant & 16);
    pluginevents::refreshSubscriptions();
    const auto mask = pluginevents::subscriptionMask("demo");
    printf("mask %u\n", static_cast<unsigned>(mask));
    const pluginevents::Var book = {"book", "/demo.epub"};
    for (int i = 0; i < static_cast<int>(pluginevents::Event::COUNT); ++i) {
      pluginevents::emit(static_cast<pluginevents::Event>(i), &book, 1);
    }
    dump();
    return 0;
  }
  if (c == 58) {
    file(dir + "/device.json",
         R"({"events":{"reader.exit":{"request":{"url":"http://127.0.0.1/{event.id}","body":"{event.book}"}}}})");
    pluginevents::refreshSubscriptions();
    file(queue, R"({"e":"reader.exit","id":73,"vars":{"book":55}})");
    response(200);
    pluginevents::drain(nullptr);
    dump();
    return 0;
  }
  if (c == 50) {
    pluginhttp::Value browse;
    assert(browse.parse(R"({"url":"{cfg.host}","headers":{"X-A":"old","X-B":4,"X-A":"new"},
                            "lists_headers":{"X-A":"old","X-B":4,"X-A":"index"}})"));
    pluginhttp::RequestSpec request;
    pluginhttp::Headers headers{{"Stale", "entry"}};
    pluginhttp::readRequest(browse, "GET", request, &headers);
    assert(request.method == "GET" && request.url == "{cfg.host}" && request.body.empty());
    assert((headers == pluginhttp::Headers{{"X-A", "index"}, {"X-B", ""}}));
    assert((request.headers == pluginhttp::Headers{{"X-A", "new"}, {"X-B", ""}}));
    const std::string raw = "a b/%20?x=#&é\x7f\r\n";
    assert(pluginhttp::urlEncodeQuery(raw) == "a%20b%2F%2520%3Fx%3D%23%26%C3%A9%7F%0D%0A");
    for (unsigned byte = 0; byte <= 255; ++byte) {
      const std::string input(1, static_cast<char>(byte));
      const std::string url = pluginhttp::escapeUrl(input);
      const std::string encoded = pluginhttp::urlEncodeQuery(input);
      if (byte <= 0x20 || byte >= 0x7f) {
        assert(url == encoded);
      } else {
        assert(url.empty());
        const bool unreserved = (byte >= '0' && byte <= '9') || (byte >= 'A' && byte <= 'Z') ||
                                (byte >= 'a' && byte <= 'z') || std::string("-_.~").find(input) != std::string::npos;
        assert(unreserved ? encoded == input : encoded.starts_with('%') && encoded.size() == 3);
      }
    }
    String out;
    response(200);
    assert(shipping::request(nullptr, "https://example/" + raw, "POST", raw, {{"X-Test", raw}}, out, 16) == 200);
    const auto seen = [](const std::string& line) {
      return std::find(oracle::trace.begin(), oracle::trace.end(), line) != oracle::trace.end();
    };
    assert(seen("begin https://example/a%20b/%20?x=#&%C3%A9%7F%0D%0A"));
    assert(seen("header X-Test " + raw));
    assert(seen("request POST " + std::to_string(raw.size()) + " " +
                std::to_string(oracle::hash(reinterpret_cast<const uint8_t*>(raw.data()), raw.size()))));
    return 0;
  }
#ifdef PLUGIN_JSON_FAULTS
  if (c == 51) {
    const std::string other = "/plugins/other";
    oracle::dirs.insert(other);
    file(dir + "/device.json", R"({"events":{"reader.exit":{"require_meta":"id","connect":true}}})");
    file(other + "/device.json", R"({"events":{"reader.exit":{}}})");
    pluginevents::refreshSubscriptions();
    const std::string path = "/a-book-with-a-long-name.epub";
    file(path + ".meta.json", R"({"id":"present"})");
    const pluginevents::Var book = {"book", path.c_str()};
    const std::string previous = "{\"e\":\"reader.exit\"}\n";
    file(queue, previous);
    file(other + "/events.jsonl", previous);
    oracle::fault = "concat";
    pluginevents::emit(pluginevents::Event::ReaderExit, &book, 1);
    oracle::fault.clear();
    for (const auto& outbox : {queue, other + "/events.jsonl"}) {
      const auto& old = oracle::files.at(outbox);
      assert(std::string(old.begin(), old.end()) == previous);
    }
    for (unsigned fault = 1; fault <= 24; ++fault) {
      oracle::files.erase(queue);
      oracle::files.erase(other + "/events.jsonl");
      json_fault::failAt = json_fault::attempts + fault;
      pluginevents::emit(pluginevents::Event::ReaderExit, &book, 1);
      json_fault::failAt = 0;
      const auto& bytes = oracle::files.at(other + "/events.jsonl");
      assert(std::string(bytes.begin(), bytes.end()).find(path) != std::string::npos);
      assert(oracle::files.contains(queue) && pluginevents::wantsConnectAny());
    }
    assert(json_fault::attempts == 0);
    return 0;
  }
#endif
  if (c == 49) {
    const std::string other = "/plugins/other";
    oracle::dirs.insert(other);
    file(
        dir + "/device.json",
        R"({"events":{"reader.exit":{"require_meta":42},"reader.open":{"require_meta":true},"sleep.enter":{"require_meta":"id","download":{"url":"https://image","dest":"/sleep.bmp"}},"book.downloaded":{"require_meta":"id","request":{"url":"https://send/{meta.id}"}}}})");
    file(other + "/device.json", R"({"events":{"sleep.enter":{"require_meta":"external"}}})");
    pluginevents::refreshSubscriptions();
    assert(!pluginevents::anySubscriber(pluginevents::Event::ReaderExit));
    assert(!pluginevents::anySubscriber(pluginevents::Event::ReaderOpen));
    const pluginevents::Var book = {"book", "/book.epub"};
    const pluginevents::Var path = {"path", "/book.epub"};
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    file("/book.epub.meta.json", R"({"id":""})");
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    file("/book.epub.meta.json", "{");
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    assert(!oracle::files.contains(queue));
    assert(!pluginevents::wantsConnectAny());
    file("/book.epub.meta.json", R"({"id":42})" + std::string(2048, ' '));
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    assert(!oracle::files.contains(queue));
    // Released catalog templates interpolate an unquoted ID such as 00123.
    file("/book.epub.meta.json", R"({"id":00123})");
    pluginhttp::Headers fields;
    std::string token;
    assert(pluginhttp::authorize({{}, {}, "/book.epub.meta.json", token, fields}, nullptr, nullptr));
    assert(fields.empty());
    pluginevents::emit(pluginevents::Event::BookDownloaded, &path, 1);
    assert(oracle::files.contains(queue));
    response(204);
    pluginevents::drain(nullptr);
    assert(std::find(oracle::trace.begin(), oracle::trace.end(), "begin https://send/123") != oracle::trace.end());
    for (const char* bad : {"{id:00123}", "{'id':1}", R"({"id":+1})", R"({"id":001.2})", R"({"id":1}tail)"}) {
      file("/book.epub.meta.json", bad);
      pluginevents::emit(pluginevents::Event::BookDownloaded, &path, 1);
      assert(!oracle::files.contains(queue));
    }
    file("/book.epub.meta.json", R"({"id":42})");
    pluginevents::emit(pluginevents::Event::BookDownloaded, &path, 1);
    assert(oracle::files.contains(queue));
    assert(!pluginevents::wantsConnectAny());
    response(204);
    pluginevents::drain(nullptr);
    assert(std::find(oracle::trace.begin(), oracle::trace.end(), "begin https://send/42") != oracle::trace.end());
    oracle::trace.clear();
    const pluginevents::Var protectedBook = {"book", "/.crosspoint/wifi.json"};
    file("/.crosspoint/wifi.json.meta.json", R"({"id":"protected"})");
    pluginevents::emit(pluginevents::Event::SleepEnter, &protectedBook, 1);
    assert(!oracle::files.contains(queue));
    assert(oracle::trace.empty());
    file("/book.epub.meta.json", R"({"id":true,"external":[]})");
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    assert(!oracle::files.contains(queue));
    file("/book.epub.meta.json", R"({"id":"123"})");
    oracle::trace.clear();
    pluginevents::emit(pluginevents::Event::SleepEnter, &book, 1);
    assert(oracle::files.contains(queue));
    assert(!oracle::files.contains(other + "/events.jsonl"));
    assert(std::count(oracle::trace.begin(), oracle::trace.end(), "open /book.epub.meta.json 0 1") == 1);
    assert(pluginevents::wantsConnectAny());
    oracle::files.erase(queue);
    file(dir + "/device.json",
         R"({"events":{"reader.open":{"require_meta":"id"},"reader.exit":{"require_meta":"id","connect":true}}})");
    file(other + "/device.json", R"({"events":{"reader.exit":{}}})");
    pluginevents::refreshSubscriptions();
    for (const char* contents : {R"({"id":5.5})", R"({"different":"present"})"}) {
      file("/book.epub.meta.json", contents);
      pluginevents::emit(pluginevents::Event::ReaderExit, &book, 1);
      assert(!oracle::files.contains(queue));
      assert(oracle::files.erase(other + "/events.jsonl") == 1);
      assert(!pluginevents::wantsConnectAny());
    }
    file("/book.epub.meta.json", R"({"id":5})");
    for (const auto event : {pluginevents::Event::ReaderOpen, pluginevents::Event::ReaderExit}) {
      pluginevents::emit(event, &book, 1);
      assert(oracle::files.erase(queue) == 1);
    }
    return 0;
  }
  std::string manifest =
      R"({"token":{"file":"token.json","path":"auth.token"},"config":{"file":"config.json"},"auth":{"type":"password","token_path":"access_token","request":{"url":"https://auth","body":"{cfg.secret}:{event.book}","headers":{"Auth":"{token}"}}},"events":{"unknown":{},"reader.exit":{"connect":true,"request":{"url":"https://send/{event.id}","headers":{"Auth":"{token}"},"body":"{event.book}|{event.percent}|{event.ts}|{cfg.secret}|{meta.id}"},"toast":"Sent {event.book}"},"sleep.enter":{"download":{"url":"https://image","dest":"/sleep.bmp"}}}})";
#ifdef PLUGIN_TOKEN_LIFETIME
  if (c == 48)
    manifest =
        R"({"token":{"file":"token.json","path":"auth.token"},"auth":{"type":"password","token_path":"access_token","request":{"url":"https://auth"}},"events":{"reader.exit":{"request":{"url":"https://send","headers":{"Auth":"{token}"}},"toast":"{token}"}}})";
#endif
  if (c == 20) manifest = R"({"events":{"reader.exit":{}}})";
  if (c == 21) manifest = "{";
  if (c == 22)
    manifest = R"({"events":{"reader.exit":{"download":{"url":"https://image","dest":"/.crosspoint/wifi.json"}}}})";
  if (c == 23) manifest = R"({"events":{"reader.exit":{"download":{"url":"https://image","dest":"/book.epub"}}}})";
  if (c == 38)
    manifest =
        R"({"events":{"reader.exit":{"download":{"url":"","dest":"/empty.bmp"},"request":{"url":"https://ignored"}}}})";
  if (c == 24)
    manifest = R"({"events":{"reader.exit":{"download":{"url":"https://image"},"request":{"url":"https://ignored"}}}})";
  file(dir + "/device.json", manifest);
  file(dir + "/token.json", R"({"auth":{"token":"old"}})");
  file(dir + "/config.json", R"({"secret":"value","n":42,"b":true,"nested":{},"null":null})");
  file("/book.epub.meta.json", R"({"id":"123"})");
  if (c == 25) SETTINGS.pluginsEnabled = false;
  if (c == 26) file(dir + "/.installing", "");
  if (c == 27) {
    oracle::dirs.insert("/.crosspoint/plugins");
    oracle::dirs.insert("/.crosspoint/plugins/demo");
  }
  if (c == 34) {
    for (int i = 0; i < 10; i++) {
      const auto p = "/plugins/a" + std::to_string(i);
      oracle::dirs.insert(p);
      file(p + "/device.json", manifest);
    }
  }
  if (c == 35) {
    const std::string p = "/plugins/abcdefghijklmnopqrstuvwxyz";
    oracle::dirs.insert(p);
    file(p + "/device.json", manifest);
  }
  if (c == 36) {
    const std::string p = "/plugins/abcdefghijklmnopqrstuvw";
    oracle::dirs.insert(p);
    file(p + "/device.json", manifest);
  }
  if (c == 41) file(dir + "/token.json", R"({"auth":{"token":123456789}})");
  if (c == 42) file(dir + "/config.json", std::string(2049, 'x'));
  pluginevents::refreshSubscriptions();
  printf("MASK %u ANY %d\n", pluginevents::subscriptionMask("demo"),
         pluginevents::anySubscriber(pluginevents::Event::ReaderExit));
  const pluginevents::Var vars[] = {{"book", "/book.epub"}, {"percent", "74"}};
  if (c == 1) file(queue, std::string(4097, 'x'));
  if (c == 2) file(queue, std::string(4096, 'x'));
  if (c == 3) oracle::fault = "open";
  if (c == 4) oracle::fault = "write";
  if (c == 37) {
    const pluginevents::Var duplicates[] = {{"book", "first"}, {"book", "second\"\n"}, {"percent", ""}};
    pluginevents::emit(pluginevents::Event::ReaderExit, duplicates, 3);
  } else if (c == 5) {
    std::string big(550, 'x');
    pluginevents::Var v = {"book", big.c_str()};
    pluginevents::emit(pluginevents::Event::ReaderExit, &v, 1);
  } else
    pluginevents::emit(pluginevents::Event::ReaderExit, vars, 2);
  oracle::fault.clear();
  pluginevents::emit(pluginevents::Event::SleepEnter, vars, 2);
  if (c == 6) file(queue, "\ninvalid\n{\"e\":\"removed\"}\n{\"e\":\"reader.exit\",\"vars\":{\"book\":\"/book.epub\"}}");
  if (c == 46) file(queue, std::string(4609, 'x'));
  printf("CONNECT %d\n", pluginevents::wantsConnectAny());
#ifdef PLUGIN_TOKEN_LIFETIME
  if (c == 48) {
    response(401);
    response(200, "{\"access_token\":\"" + std::string(8173, 't') + "\"}");
    response(204);
  } else
#endif
      if (c == 7 || c == 40 || (c >= 52 && c <= 56)) {
    response(401);
    response(200, R"({"access_token":"fresh"})");
    response(204);
  } else if (c == 8) {
    response(403);
    response(200, R"({"access_token":"fresh"})");
    response(500);
  } else if (c == 9) {
    response(401);
    response(200, "{}");
  } else if (c == 10)
    response(500);
  else if (c == 11)
    response(200, "partial", false);
  else
    response(200);
  response(c == 12 ? 404 : 200, "image");
  response(200);
  file("/sleep.bmp", "old-image");
  if (c == 13) oracle::fault = "backup";
  if (c == 14) oracle::fault = "swap";
  if (c == 15) oracle::fault = "rename";
  if (c == 39) oracle::fault = "restore";
  if (c == 16) oracle::fault = "rewrite";
  if (c == 17) oracle::fault = "read";
  if (c == 18) oracle::fault = "read-oom";
  if (c == 19 || c == 40) oracle::fault = "write";
  if (c == 44) file(dir + "/device.json", "{");
  if (c == 45) file(dir + "/device.json", R"({"events":{}})");
  if (c == 47) SETTINGS.pluginsEnabled = false;
  GfxRenderer renderer;
  if (c >= 52 && c <= 56) {
    // The initial 401, token refresh, retry and following download all cost one attempt.
    const bool deadline = c == 56;
    const auto attempts = static_cast<size_t>(deadline ? 1 : c - 51);
    if (deadline) oracle::responses[0].delayMs = 10;
    const auto original = oracle::files.at(queue);
    pluginevents::drain(&renderer, 4, {deadline ? 0 : attempts, deadline ? 10u : 0u});
    assert(oracle::responseIndex == attempts);
    if (attempts < 3) {
      assert(oracle::files.at(queue) == original);
    } else if (attempts == 3) {
      const auto& pending = oracle::files.at(queue);
      assert(!pending.empty() && pending.size() < original.size());
    } else {
      assert(!oracle::files.count(queue));
    }
    return 0;
  }
  pluginevents::drain(&renderer, (c == 16 || c == 43) ? 1 : c == 28 ? 0 : 4);
  if (c >= 29 && c <= 33) {
    pluginhttp::Value doc;
    assert(doc.parse(R"({"a":[{"n":123}],"s":"x","b":true,"f":1.5,"null":null})"));
    for (const auto* path :
         {"a.0.n", "..a..0x.n.", "a.42949672960.n", "a.184467440737095516160.n", "b", "f", "null", "missing", "s"})
      printf("VALUE %s %s\n", path, pluginhttp::variantToString(pluginhttp::resolvePath(doc, path)).c_str());
    std::string s = "{x}{x}-{y}";
    pluginhttp::substituteAll(s, "{x}", "{x}!");
    printf("SUB %s\n", s.c_str());
    printf("URL %s\n", pluginhttp::urlEncodeQuery("a /+_~é").c_str());
    for (const auto* path : {"a..b.", "", "0.1"})
      printf("TOKEN %s %d\n", path, pluginhttp::saveTokenToFile(dir + "/save.json", path, "q\"\n"));
    if (c == 30) oracle::fault = "write";
    if (c == 31) oracle::fault = "reserve";
    if (c == 32) oracle::fault = "concat";
    String out = "prior";
    response(400, "error");
    oracle::responseIndex = oracle::responses.size() - 1;
    printf("HTTP %d\n", shipping::request(nullptr, "https://example", "GET", "", {}, out, c == 33 ? 2 : 16));
    printf("BODY %s\n", out.c_str());
    printf("SAVE %d\n", pluginhttp::saveTokenToFile(dir + "/save.json", "a.b", "new"));
  }
  dump();
#ifdef PLUGIN_TOKEN_LIFETIME
  printf("MEM toast_peak=%zu toast_live=%zu toast_large=%zu\n", allocation_probe::peak, allocation_probe::toastLive,
         allocation_probe::toastLarge);
#endif
#ifdef PLUGIN_JSON_FAULTS
  printf("MEM json_attempts=%zu peak_bytes=%zu live_bytes=%zu\n", json_fault::attempts, json_fault::peak,
         json_fault::live);
#endif
}
