// Included after the shipping web server in the catalog-on host oracle.
#include <sstream>

#include "CatalogPhysical.h"
namespace replay {
std::string decode(std::string_view value) {
  std::string result;
  for (size_t i = 0; i < value.size(); i += 2) result += char(std::stoi(std::string(value.substr(i, 2)), nullptr, 16));
  return result;
}
std::vector<std::string> fields(std::string_view line) {
  std::vector<std::string> result;
  for (;;) {
    auto pos = line.find(':');
    result.emplace_back(line.substr(0, pos));
    if (pos == std::string_view::npos) return result;
    line.remove_prefix(pos + 1);
  }
}
void events(CrossPointWebServer& app, const std::string& line) {
  auto& s = *app.server;
  RequestHandler* handler = nullptr;
  std::istringstream stream(line);
  std::string event;
  while (std::getline(stream, event, ';')) {
    auto f = fields(event);
    if (event[0] == 'Q') {
      const std::string method = decode(f[0].substr(1));
      static const std::map<std::string, HTTPMethod> methods = {
          {"GET", HTTP_GET},       {"POST", HTTP_POST},       {"HEAD", HTTP_HEAD},         {"PUT", HTTP_PUT},
          {"DELETE", HTTP_DELETE}, {"OPTIONS", HTTP_OPTIONS}, {"PROPFIND", HTTP_PROPFIND}, {"LOCK", HTTP_LOCK},
          {"UNLOCK", HTTP_UNLOCK}, {"MKCOL", HTTP_MKCOL},     {"MOVE", HTTP_MOVE},         {"COPY", HTTP_COPY}};
      s.requestMethod = methods.at(method);
      s.requestUri = String(decode(f[1]));
      s._hostHeader = String(decode(f[4]));
      s.headers.clear();
      s.args.clear();
      const char* names[] = {"Authorization", "If-None-Match", "Depth", "Destination", "Overwrite", "If",
                             "Lock-Token",    "Timeout"};
      for (size_t i = 0; i < 8; i++) s.headers[names[i]] = String(decode(f[5 + i]));
      for (size_t i = 13; i < f.size(); i++) {
        auto eq = f[i].find('=');
        s.args.emplace(decode(f[i].substr(0, eq)), String(decode(f[i].substr(eq + 1))));
      }
      handler = nullptr;
      for (auto& h : s.handlers)
        if (h->canHandle(s, s.method(), s.uri())) {
          handler = h.get();
          break;
        }
    } else if (event[0] == 'U' || event[0] == 'R') {
      assert(handler);
      auto data = decode(f[2]);
      auto* bytes = reinterpret_cast<uint8_t*>(data.data());
      int stage = event[1] - '0';
      if (event[0] == 'U') {
        s.part = {static_cast<HTTPUploadStatus>(stage), String(decode(f[4])), bytes, data.size()};
        handler->upload(s, s.uri(), s.part);
        s.part.buf = nullptr;
      } else {
        assert(handler->canRaw(s, s.uri()));
        HTTPRaw raw{static_cast<HTTPRawStatus>(stage), bytes, data.size(), std::stoul(f[1])};
        handler->raw(s, s.uri(), raw);
      }
    } else if (event == "abort") {
      app.abortWsUpload("WEB");
    } else if (event[0] == '0' || event[0] == '1') {
      auto kind = std::stoi(f[1]) - 1;
      if (kind > 3) continue;
      auto payload = decode(f[2]);
      app.onWebSocketEvent(event[0] - '0', static_cast<WStype_t>(kind), reinterpret_cast<uint8_t*>(payload.data()),
                           payload.size());
    } else {
      auto next = [&] {
        if (!handler || !handler->handle(s, s.method(), s.uri())) s.fallback();
        return true;
      };
      if (s.middleware)
        s.middleware(s, next);
      else
        next();
    }
  }
}
}  // namespace replay
int main() {
  std::string line;
  while (std::getline(std::cin, line)) {
    host::trace.clear();
    host::files.clear();
    host::connected = true;
    host::now = 1000;
    host::chunkStaticBodies = true;
    host::add("/", "", true);
    host::add("/books", "", true);
    host::add("/books/a.epub", "original");
    host::add("/book.epub", "abc");
    host::add("/folder", "", true);
    host::cancelled = line[0] == 'C';
    {
      CrossPointWebServer app;
      app.server = std::make_unique<CrossPointHttpServer>(80);
      app.wsServer = std::make_unique<WebSocketsServer>();
      app.running = true;
      app.apMode = line[0] == 'A';
      app.setUploadCancelCheck([] { return host::cancelled; });
      app.registerRoutes();
      host::trace.clear();
      if (line[0] == 'L') {
        std::istringstream input(line.substr(1));
        auto& server = *app.server;
        input >> pluginhttp::chunked >> pluginhttp::responseSize >> server.relayQuota >> server.abortAfter;
        server.args["plain"] = R"({"plugin":"p","url":"https://example.test"})";
        app.handleRelay();
        std::cout << host::hex(reinterpret_cast<const uint8_t*>(server.wire.data()), server.wire.size()) << '\n';
        continue;
      }
      replay::events(app, line.substr(1));
    }
    for (const auto& op : host::trace)
      std::cout << host::hex(reinterpret_cast<const uint8_t*>(op.data()), op.size()) << ';';
    std::cout << '|';
    for (const auto& [path, node] : host::files) {
      std::cout << host::hex(reinterpret_cast<const uint8_t*>(path.data()), path.size()) << ':' << node->directory
                << ':' << host::hex(reinterpret_cast<const uint8_t*>(node->bytes.data()), node->bytes.size()) << ';';
    }
    std::cout << '\n';
  }
}
