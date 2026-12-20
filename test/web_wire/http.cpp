#include <Arduino.h>
#include <xp_web.h>

#include "Methods.h"
#include "Oracle.h"
#include "Socket.h"
#include "UploadIngress.h"
#define memccpy_P memccpy
using PGM_P = const char*;
using PGM_VOID_P = const void*;

#define log_e(...)
#define log_v(...)
#define log_w(...)
#define FPSTR(x) x
#define HTTP_UPLOAD_BUFLEN 1436
#define HTTP_RAW_BUFLEN 1436
#define WEBSERVER_MAX_POST_ARGS 32
#define HTTP_MAX_POST_WAIT 5000
#define HTTP_MAX_SEND_WAIT 5000
#define HTTP_MAX_DATA_WAIT 5000
#define HTTP_MAX_CLOSE_WAIT 5000
constexpr size_t CONTENT_LENGTH_UNKNOWN = SIZE_MAX, CONTENT_LENGTH_NOT_SET = SIZE_MAX - 1;
const char* Content_Length = "Content-Length";
const char* Content_Type = "Content-Type";
const char* filename = "filename";
namespace mime {
enum { html, txt };
struct Mime {
  const char* mimeType;
};
Mime mimeTable[] = {{"text/html"}, {"text/plain"}};
}  // namespace mime
enum HTTPClientStatus { HC_NONE, HC_WAIT_READ, HC_WAIT_CLOSE };
enum { RAW_START, RAW_WRITE, RAW_END, RAW_ABORTED };
enum { UPLOAD_FILE_START, UPLOAD_FILE_WRITE, UPLOAD_FILE_END, UPLOAD_FILE_ABORTED };
struct HTTPRaw {
  int status;
  size_t totalSize, currentSize;
  uint8_t buf[HTTP_RAW_BUFLEN];
};
struct HTTPUpload {
  int status;
  String name, filename, type;
  size_t totalSize, currentSize;
  uint8_t buf[HTTP_UPLOAD_BUFLEN];
};

struct WebServer;
struct RequestHandler {
  virtual ~RequestHandler() = default;
  virtual bool canHandle(WebServer&, HTTPMethod, const String&) { return false; }
  virtual bool canRaw(WebServer&, const String&) { return false; }
  virtual void raw(WebServer&, const String&, HTTPRaw&) {}
  virtual bool handle(WebServer&, HTTPMethod, const String&) { return false; }
  bool canUpload(WebServer&, const String& uri) {
    return uri == "/upload" || uri == "/api/fonts/upload" || uri == "/api/plugin-fs";
  }
  void upload(WebServer&, const String&, HTTPUpload&);
  RequestHandler* next() { return nullptr; }
};
constexpr const char* keys[] = {"Authorization", "If-None-Match", "Depth", "Destination", "Overwrite", "If",
                                "Lock-Token",    "Timeout"};
struct WebServer {
  struct RequestArgument {
    String key, value;
    RequestArgument* next = nullptr;
  };
  struct Chain {
    void runChain(WebServer&, std::function<bool()> f) { f(); }
  };
  Chain* _chain = nullptr;
  Listener _server;
  NetworkClient _currentClient;
  bool _collectAllHeaders = false, _chunked = false, _corsEnabled = true, _nullDelay = false;
  int _clientContentLength = 0, _currentArgCount = 0, _postArgsLen = 0, _responseCode = 0, _headerKeysCount = 8,
      _responseHeaderCount = 0;
  uint8_t _currentVersion = 0;
  unsigned _statusChange = 0;
  HTTPClientStatus _currentStatus = HC_NONE;
  HTTPMethod _currentMethod = HTTP_ANY;
  RequestArgument fields[8], *_currentHeaders = fields, *_currentArgs = nullptr, *_postArgs = nullptr,
                             *_responseHeaders = nullptr;
  RequestHandler *_currentHandler = nullptr, *_firstHandler = nullptr;
  std::unique_ptr<HTTPRaw> _currentRaw;
  std::unique_ptr<HTTPUpload> _currentUpload;
  String _currentUri, _hostHeader;
  size_t _contentLength = CONTENT_LENGTH_NOT_SET;
  std::string calls, commands;
  bool ap = false;
  WebServer() {
    for (int i = 0; i < 8; i++) {
      fields[i].key = keys[i];
      if (i) fields[i - 1].next = fields + i;
    }
  }
  ~WebServer() {
    delete[] _currentArgs;
    delete[] _postArgs;
    _clearResponseHeaders();
  }
  String uri() const { return _currentUri; }
  HTTPMethod method() const { return _currentMethod; }
  int clientContentLength() const { return _clientContentLength; }
  NetworkClient client() { return _currentClient; }
  String header(const char* key) {
    for (auto& field : fields)
      if (field.key == key) return field.value;
    return {};
  }
  void collectAllHeaders() { abort(); }
  bool _collectHeader(const char*, const char*);
  void _parseArguments(const String&);
  static String urlDecode(const String&);
  String arg(const String&) const;
  bool hasArg(const String&) const;
  int _uploadReadByte(NetworkClient&);
  void _uploadWriteByte(uint8_t);
  bool _parseFormUploadAborted();
  bool _parseRequest(NetworkClient&);
  bool _parseForm(NetworkClient&, const String&, uint32_t);
  bool _handleRequest();
  void handleClient();
  const String version() const;
  String responseCodeToString(int);
  void _prepareHeader(String&, int, const char*, size_t);
  void _clearResponseHeaders();
  void _finalizeResponse();
  void sendHeader(const String&, const String&, bool = false);
  void setContentLength(size_t n) { _contentLength = n; }
  void _currentClientWrite(const char* p, size_t n) {
    if (_currentClient.write(p, n) < n) _currentClient.stop();
  }
  void send_P(int, PGM_P, PGM_P, size_t);
  void sendContent_P(PGM_P, size_t);
  void _currentClientWrite_P(const char* p, size_t n) { _currentClientWrite(p, n); }
  void nativeSend(int, const char*, const String&);
  void nativeContent(const char*, size_t);
  void recordHead(int code, const char* type, size_t size) {
    for (auto* f = _responseHeaders; f; f = f->next) commands += "H" + hex(f->key) + ":" + hex(f->value) + ";";
    auto len = _contentLength == CONTENT_LENGTH_NOT_SET ? size : _contentLength;
    commands +=
        "S" + std::to_string(code) + ":" + hex(type) + ":" + (len == SIZE_MAX ? "-" : std::to_string(len)) + ";";
  }
  void send(int code, const char* type, const String& body) {
    recordHead(code, type, body.size());
    nativeSend(code, type, body);
  }
  void sendContent(const String& s) { sendContent(s.data(), s.size()); }
  void sendContent(const char* p, size_t n) {
    commands += "B" + hex({p, n}) + ";";
    nativeContent(p, n);
  }
  void snapshot() {
    calls += "Q" + hex(_http_method_str[_currentMethod]) + ":" + hex(_currentUri) + ":" +
             std::to_string(_currentVersion) + ":" + std::to_string(_clientContentLength) + ":" + hex(_hostHeader);
    for (auto& f : fields) calls += ":" + hex(f.value);
    for (int i = 0; i < _postArgsLen; i++) calls += ":" + hex(_postArgs[i].key) + "=" + hex(_postArgs[i].value);
    for (int i = 0; i < _currentArgCount; i++)
      calls += ":" + hex(_currentArgs[i].key) + "=" + hex(_currentArgs[i].value);
    calls += ";";
  }
};

#include "Transport.inc"
static XpWebText requestHeader(void* ctx, const char* key) {
  auto& s = *static_cast<WebServer*>(ctx);
  for (auto& field : s.fields)
    if (field.key == key) return {reinterpret_cast<const uint8_t*>(field.value.data()), field.value.size()};
  return {};
}
static void sendAsset(void* ctx, XpWebText data, const char* mime) {
  auto& s = *static_cast<WebServer*>(ctx);
  s.recordHead(200, mime, data.len);
  s.commands += "B" + hex(bytes(data.data, data.len)) + ";";
  s.send_P(200, mime, reinterpret_cast<const char*>(data.data), data.len);
}
#include "Pages.h"
#include "network/WebDAVHandler.cpp"

extern "C" bool xp_test_web_move(const uint8_t*, size_t, const uint8_t*, size_t) { return true; }
struct Dispatch : RequestHandler {
  WebDAVHandler dav;
  const char* app = nullptr;
  bool canHandle(WebServer& s, HTTPMethod method, const String& uri) override {
    app = lookup(method, uri);
    return app || dav.canHandle(s, method, uri);
  }
  bool canRaw(WebServer& s, const String& uri) override { return dav.canRaw(s, uri); }
  void raw(WebServer& s, const String& uri, HTTPRaw& r) override {
    s.snapshot();
    s.calls += "R" + std::to_string(r.status) + ":" + std::to_string(r.totalSize) + ":" +
               hex(bytes(r.buf, r.currentSize)) + ";";
    dav.raw(s, uri, r);
  }
};
void RequestHandler::upload(WebServer& s, const String&, HTTPUpload& u) {
  if (s.client().p->mode == 'C' && u.status == UPLOAD_FILE_WRITE) s.client().stop();
  s.snapshot();
  s.calls += "U" + std::to_string(u.status) + ":" + std::to_string(u.totalSize) + ":" +
             hex(bytes(u.buf, u.currentSize)) + ":" + hex(u.name) + ":" + hex(u.filename) + ":" + hex(u.type) + ";";
}
bool WebServer::_handleRequest() {
  snapshot();
  if (ap && (_currentMethod == HTTP_GET || _currentMethod == HTTP_HEAD) && isForeignHost(_hostHeader.c_str())) {
    calls += "redirect;";
    sendHeader("Location", "http://192.168.4.1/", true);
    send(302, "text/plain", "");
    return true;
  }
  auto& dispatch = *static_cast<Dispatch*>(_firstHandler);
  if (!dispatch.app && _currentHandler) {
    calls += "D" + std::to_string(methodId(_currentMethod)) + ";";
    dispatch.dav.handle(*this, _currentMethod, _currentUri);
    if (!client().p->stream.empty()) commands += "B" + hex(client().p->stream) + ";";
  } else {
    calls += dispatch.app ? std::string("A") + dispatch.app + ";" : "F;";
    if (dispatch.app && page(*this, dispatch.app)) {
      _finalizeResponse();
      return true;
    }
    if (_currentUri == "/api/files") {
      setContentLength(CONTENT_LENGTH_UNKNOWN);
      send(200, "application/json", "");
      sendContent("[");
      sendContent("1234567890]");
    } else if (_currentUri == "/download") {
      setContentLength(5);
      sendHeader("Content-Disposition", "attachment");
      send(200, "application/octet-stream", "");
      sendContent("ab");
      sendContent("c\0d", 3);
    } else
      send(dispatch.app ? 200 : 404, "text/plain", "probe");
  }
  _finalizeResponse();
  return true;
}
#ifndef SESSION_ORACLE
int main() {
  size_t split, quota;
  unsigned pause, ap;
  std::string wire;
  while (std::cin >> ap >> split >> quota >> pause >> wire) {
    oracle::reset();
    oracle::files["/book.epub"] = {'a', 'b', 'c'};
    oracle::dirs = {"/", "/folder"};
    Pipe socket{unhex(wire), {}, split, 0, quota, true, pause};
    if (ap == 2 || ap == 3) {
      // Parent relay at 9e11effd7, using the pinned WebServer writer.
      WebServer old;
      old._currentClient = NetworkClient(&socket);
      old._currentVersion = 1;
      old.sendHeader("X-Relay-Status", "201");
      old.sendHeader("X-Relay-Headers", R"([["X-Test","a"],["X-Test","b"]])");
      old.setContentLength(ap == 3 ? CONTENT_LENGTH_UNKNOWN : split);
      old.send(200, "application/octet-stream", "");
      const std::string body(split, 'r');
      for (size_t i = 0; i < split; i += 4096) {
        if (pause && i == pause) socket.open = false;
        old.sendContent(body.data() + i, std::min<size_t>(4096, split - i));
        if (!old.client().connected()) break;
      }
      if (old.client().connected() && ap == 3) old.sendContent("");
      std::cout << hex(socket.output) << '\n';
      continue;
    }
    Listener::pending.push_back(&socket);
    Dispatch dispatch;
    WebServer server;
    server._firstHandler = &dispatch;
    server.ap = ap;
    now = 0;
    server.handleClient();
    if (server._currentStatus == HC_WAIT_READ) {
      now = 5001;
      server.handleClient();
    }
    std::cout << server.calls << "|" << (server._currentStatus != HC_NONE) << hex(socket.output) << "|"
              << server.commands << '\n';
  }
}
#endif
