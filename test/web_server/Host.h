#pragma once

#include <ArduinoJson.h>

#include <array>
#include <cassert>
#include <cstdarg>
#include <cstdio>
#include <cstring>
#include <functional>
#include <iostream>
#include <map>
#include <memory>
#include <optional>
#include <regex>
#include <string_view>
#include <utility>
#include <vector>

#include "../hal_fake_strict.h"
#include "src/network/ProtectedPaths.h"
#include "stubs/WString.h"

namespace ArduinoJson {
template <>
struct Converter<String> {
  static void toJson(const String& value, JsonVariant dst) { dst.set(static_cast<const std::string&>(value)); }
  static String fromJson(JsonVariantConst src) { return src.as<std::string>(); }
  static bool checkJson(JsonVariantConst src) { return src.is<const char*>(); }
};
}  // namespace ArduinoJson

namespace host {
inline std::string hex(const uint8_t* data, size_t size) {
  constexpr char digits[] = "0123456789abcdef";
  std::string out;
  out.reserve(size * 2);
  for (size_t i = 0; i < size; ++i) {
    out += digits[data[i] >> 4];
    out += digits[data[i] & 15];
  }
  return out;
}
inline std::vector<std::string> trace;
inline uint32_t now = 1000;
inline std::string discoveryPacket;
inline std::string serialBytes = "TEST-SERIAL";
inline std::string failOperation;
inline int failAfter = -1;
inline bool cancelled = false, connected = true;
inline bool cryptoTrace = false;
inline bool chunkStaticBodies = false;
inline std::function<void()> beforeResume;
inline std::function<void()> httpDispatch;
inline std::function<void()> beforeResponse;
inline const String* headerScratch = nullptr;
inline void cryptoInput(const char* name, const uint8_t* p, size_t n) {
  if (cryptoTrace) trace.push_back(std::string("crypto-input:") + name + ":" + hex(p, n));
}
inline size_t writeLimit = SIZE_MAX;
inline bool fail(const char* operation) {
  if (failOperation != operation || failAfter < 0) return false;
  if (failAfter-- == 0) return true;
  return false;
}
inline void log(const char* level, const char* origin, const char* format, ...) {
  char bytes[4096];
  va_list args;
  va_start(args, format);
  vsnprintf(bytes, sizeof(bytes), format, args);
  va_end(args);
  trace.push_back(
      std::string(level) + ":" + origin + ":" +
      std::regex_replace(std::string(bytes), std::regex("server=(0x[0-9a-fA-F]+|\\(nil\\))"), "server=PTR"));
}
struct Node {
  bool directory = false;
  std::string bytes;
};
inline std::map<std::string, std::shared_ptr<Node>> files;
inline void add(const std::string& path, const std::string& bytes = "", bool directory = false) {
  files[path] = std::make_shared<Node>(Node{directory, bytes});
}
}  // namespace host

// Inject the real ArduinoJson allocator without changing its parser/coercion behavior.
class WebJsonAllocator : public ArduinoJson::Allocator {
 public:
  inline static int failAfter = -1;
  inline static size_t live = 0;
  static bool fail() {
    if (failAfter < 0) return false;
    if (failAfter == 0) return true;
    --failAfter;
    return false;
  }
  void* allocate(size_t size) override {
    void* p = fail() ? nullptr : std::malloc(size);
    if (p) ++live;
    return p;
  }
  void* reallocate(void* ptr, size_t size) override { return std::realloc(ptr, size); }
  void deallocate(void* ptr) override {
    if (ptr) --live;
    std::free(ptr);
  }
};
inline WebJsonAllocator webJsonAllocator;
class WebJsonDocument : public ArduinoJson::JsonDocument {
 public:
  WebJsonDocument() : ArduinoJson::JsonDocument(&webJsonAllocator) {}
};

#define LOG_DBG(tag, ...) host::log("DBG", tag, __VA_ARGS__)
#define LOG_INF(tag, ...) host::log("INF", tag, __VA_ARGS__)
#define LOG_ERR(tag, ...) host::log("ERR", tag, __VA_ARGS__)
inline unsigned long millis() { return host::now; }
inline void delay(unsigned long n) {
  host::now += n;
  host::trace.push_back("delay:" + std::to_string(n));
}
inline void yield() { host::trace.emplace_back("yield"); }
inline void resetTaskWatchdogIfSubscribed() { host::trace.emplace_back("watchdog"); }
inline const char* memoryTranslation = "Memory error";
inline const char* tr(int) { return memoryTranslation; }
inline constexpr int STR_MEMORY_ERROR = 0;
struct Esp {
  unsigned getFreeHeap() const { return 60000; }
  unsigned getMaxAllocHeap() const { return 32000; }
};
inline Esp ESP;

template <class T>
auto makeUniqueNoThrow(size_t n) {
  using Element = std::remove_extent_t<T>;
  host::trace.push_back("alloc:" + std::to_string(n));
  return std::unique_ptr<T>(host::fail("alloc") ? nullptr : new Element[n]);
}

template <class T>
auto makeUniqueNoThrow() {
  return std::unique_ptr<T>(host::fail("alloc") ? nullptr : new T{});
}

class HalFile {
 public:
  std::shared_ptr<host::Node> node;
  std::string path;
  size_t pos = 0, entry = 0;
  bool hasImpl = false;  // Failed opens and close() retain the HAL implementation object.
  HalFile() = default;
  HalFile(std::string p, std::shared_ptr<host::Node> n) : node(std::move(n)), path(std::move(p)), hasImpl(true) {}
  HalFile(const HalFile&) = delete;
  HalFile& operator=(const HalFile&) = delete;
  HalFile(HalFile&& rhs) noexcept { *this = std::move(rhs); }
  HalFile& operator=(HalFile&& rhs) noexcept {
    if (node) close();
    node = std::move(rhs.node);
    path = std::move(rhs.path);
    pos = rhs.pos;
    entry = rhs.entry;
    hasImpl = std::exchange(rhs.hasImpl, false);
    return *this;
  }
  ~HalFile() {
    if (node) close();
  }
  explicit operator bool() const { return bool(node); }
  bool isOpen() const { return bool(node); }
  void flush() {
    hal_fake::requireImpl(hasImpl, "flush", path.c_str());
    host::trace.push_back("flush:" + path);
  }
  bool isDirectory() const {
    hal_fake::requireImpl(hasImpl, "isDirectory", path.c_str());
    return node && node->directory;
  }
  bool close() {
    hal_fake::requireImpl(hasImpl, "close", path.c_str());
    if (node) host::trace.push_back("close:" + path);
    node.reset();
    return !host::fail("close");
  }
  bool seek(size_t offset) {
    hal_fake::requireImpl(hasImpl, "seek", path.c_str());
    if (!node || host::fail("seek") || offset > node->bytes.size()) return false;
    pos = offset;
    return true;
  }
  size_t size() const {
    hal_fake::requireImpl(hasImpl, "size", path.c_str());
    return node ? node->bytes.size() : 0;
  }
  int available() const {
    hal_fake::requireImpl(hasImpl, "available", path.c_str());
    return node ? static_cast<int>(size() - pos) : 0;
  }
  size_t getName(char* out, size_t cap) const {
    hal_fake::requireImpl(hasImpl, "getName", path.c_str());
    const auto name = path.substr(path.rfind('/') + 1);
    if (cap) {
      std::strncpy(out, name.c_str(), cap);
      out[cap - 1] = 0;
    }
    return name.size();
  }
  HalFile openNextFile() {
    hal_fake::requireImpl(hasImpl, "openNextFile", path.c_str());
    size_t i = 0;
    for (auto& [name, n] : host::files) {
      auto parent = name.substr(0, name.rfind('/'));
      if (parent.empty()) parent = "/";
      if (name != path && parent == path && i++ == entry) {
        ++entry;
        host::trace.push_back("next:" + name);
        return HalFile(name, n);
      }
    }
    return HalFile(path, nullptr);  // Exhaustion still returns an entry handle with an impl.
  }
  int read(uint8_t* data, size_t n) {
    hal_fake::requireImpl(hasImpl, "read", path.c_str());
    host::trace.push_back("read:" + path + ":" + std::to_string(n));
    if (!node || host::fail("read")) return -1;
    n = std::min(n, size() - pos);
    std::memcpy(data, node->bytes.data() + pos, n);
    pos += n;
    return n;
  }
  size_t write(const uint8_t* data, size_t n) {
    hal_fake::requireImpl(hasImpl, "write", path.c_str());
    host::trace.push_back("write:" + path + ":" + std::to_string(n));
    if (!node || host::fail("write")) return 0;
    n = std::min(n, host::writeLimit);
    node->bytes.append(reinterpret_cast<const char*>(data), n);
    pos += n;
    return n;
  }
};

struct StorageStub {
  bool isDirectory(const char* p) const {
    const auto file = open(p);
    return file && file.isDirectory();
  }
  bool exists(const char* p) const {
    host::trace.push_back(std::string("exists:") + p);
    return host::files.count(p);
  }
  HalFile open(const char* p) const {
    host::trace.push_back(std::string("open:") + p);
    if (host::fail("open")) return HalFile(p, nullptr);
    auto it = host::files.find(p);
    return HalFile(p, it == host::files.end() ? nullptr : it->second);
  }
  bool openFileForWrite(const char*, const std::string& p, HalFile& file) const {
    host::trace.push_back("create:" + p);
    if (host::fail("create")) {
      file = HalFile(p, nullptr);
      return false;
    }
    host::add(p);
    file = HalFile(p, host::files[p]);
    return true;
  }
  HalFile createExclusive(const char* p) const {
    if (host::files.contains(p)) return HalFile(p, nullptr);
    HalFile file;
    openFileForWrite("WEB", p, file);
    return file;
  }
  HalFile open(const char* p, int flags) const {
    auto file = open(p);
    if (flags & 2) file.pos = file.size();
    return file;
  }
  bool openFileForRead(const char*, const char* p, HalFile& file) const {
    file = open(p);
    return bool(file);
  }
  template <class Stream>
  bool readFileToStream(const char* path, Stream& stream) const {
    const auto& bytes = host::files.at(path)->bytes;
    return stream.write(reinterpret_cast<const uint8_t*>(bytes.data()), bytes.size()) == bytes.size();
  }
  bool readFileToString(const char*, const std::string& p, size_t cap, std::string& out) const {
    auto file = open(p.c_str());
    if (!file || file.size() > cap) return false;
    out = file.node->bytes;
    return true;
  }
  bool mkdir(const char* p) const {
    host::trace.push_back(std::string("mkdir:") + p);
    if (host::fail("mkdir")) return false;
    host::add(p, "", true);
    return true;
  }
  bool remove(const char* p) const {
    host::trace.push_back(std::string("remove:") + p);
    return !host::fail("remove") && host::files.erase(p);
  }
  bool rmdir(const char* p) const {
    host::trace.push_back(std::string("rmdir:") + p);
    return remove(p);
  }
  void ensureDirectoryExists(const char* p) const {
    host::trace.push_back(std::string("ensure:") + p);
    host::add(p, "", true);
  }
  bool replaceFile(const char* from, const char* to) const {
    host::trace.push_back(std::string("replace:") + from + ":" + to);
    if (host::fail("replace") || !host::files.count(from)) return false;
    if (host::fail("rename")) {
      host::files.erase(to);
      return false;
    }
    host::files[to] = host::files[from];
    host::files.erase(from);
    return !host::fail("rename-sync");
  }
};
inline StorageStub Storage;
inline void sleepImageChanged(const char*) {}
inline void clearBookCache(const char* p) { host::trace.push_back(std::string("cache:") + p); }
inline bool removeBookFile(const char* p) {
  host::trace.push_back(std::string("removeBook:") + p);
  return Storage.remove(p);
}
extern "C" bool xp_test_web_move(const uint8_t* from, size_t len, const uint8_t* to, size_t size) {
  return Storage.replaceFile(std::string(reinterpret_cast<const char*>(from), len).c_str(),
                             std::string(reinterpret_cast<const char*>(to), size).c_str());
}
namespace library {
inline bool isLibraryBookFile(const std::string& p) {
  return p.ends_with(".epub") || p.ends_with(".txt") || p.ends_with(".md") || p.ends_with(".xtc") ||
         p.ends_with(".xtch");
}
inline void markLibraryIndexDirty() { host::trace.emplace_back("library-dirty"); }
}  // namespace library
struct SettingsStub {
  bool showHiddenFiles = false, pluginsEnabled = true;
  uint8_t toggle = 0, enumeration = 0, value = 2;
  char text[16] = "original", password[16] = "secret";
#ifdef XP_SD_FONT_CATALOG
  char sdFontFamilyName[32] = "";
#endif
  void saveToFile() const { host::trace.emplace_back("settings-save"); }
};
inline SettingsStub SETTINGS;

enum HTTPMethod {
  HTTP_GET,
  HTTP_POST,
  HTTP_OPTIONS,
  HTTP_HEAD,
  HTTP_PUT,
  HTTP_DELETE,
  HTTP_PROPFIND,
  HTTP_LOCK,
  HTTP_UNLOCK,
  HTTP_MKCOL,
  HTTP_MOVE,
  HTTP_COPY
};
enum HTTPRawStatus { RAW_START, RAW_WRITE, RAW_END, RAW_ABORTED };
struct HTTPRaw {
  HTTPRawStatus status;
  uint8_t* buf = nullptr;
  size_t currentSize = 0, totalSize = 0;
};
class WebServer;
struct Middleware {
  using Callback = std::function<bool()>;
  using Function = std::function<bool(WebServer&, Callback)>;
};
enum HTTPUploadStatus { UPLOAD_FILE_START, UPLOAD_FILE_WRITE, UPLOAD_FILE_END, UPLOAD_FILE_ABORTED };
struct HTTPUpload {
  HTTPUploadStatus status = UPLOAD_FILE_START;
  String filename;
  const uint8_t* buf = nullptr;
  size_t currentSize = 0;
};
inline constexpr size_t CONTENT_LENGTH_UNKNOWN = SIZE_MAX;
struct NetworkClient {
  void stop() {
    host::connected = false;
    host::trace.emplace_back("client-stop");
  }
  bool connected() const { return host::connected; }
  size_t write(const uint8_t* data, size_t n) const {
    host::trace.push_back("client-write:" + std::to_string(n) + ":" + host::hex(data, n));
    return host::fail("client-write") ? 0 : n;
  }
  void clear() { host::trace.emplace_back("client-clear"); }
};
using PGM_P = const char*;
struct RequestHandler {
  virtual ~RequestHandler() = default;
  virtual bool canHandle(WebServer&, HTTPMethod, const String&) = 0;
  virtual bool canUpload(WebServer&, const String&) { return false; }
  virtual bool canRaw(WebServer&, const String&) { return false; }
  virtual void raw(WebServer&, const String&, HTTPRaw&) {}
  virtual bool handle(WebServer&, HTTPMethod, const String&) = 0;
  virtual void upload(WebServer&, const String&, HTTPUpload&) {}
};
extern const std::vector<std::pair<HTTPMethod, const char*>> registeredPaths;
class WebServer {
 public:
  static void* operator new(size_t size) noexcept { return host::fail("http-alloc") ? nullptr : ::operator new(size); }
  static void operator delete(void* ptr) noexcept { ::operator delete(ptr); }
  explicit WebServer(uint16_t = 80) {}
  virtual ~WebServer() = default;
  NetworkClient _currentClient;
  uint8_t _currentVersion = 1;
  size_t relayQuota = SIZE_MAX, abortAfter = SIZE_MAX;
  std::string wire, pending;
  bool chunked = false;
  // Preserve the historical endpoint trace while also collecting exact wire bytes.
  virtual size_t _currentClientWrite(const char* p, size_t n) {
    if (!host::connected) return 0;
    if (wire.size() >= abortAfter && pending.empty()) {
      host::connected = false;
      return 0;
    }
    size_t accepted = std::min(relayQuota, n);
    relayQuota -= accepted;
    const bool head = wire.empty();
    wire.append(p, accepted);
    if (accepted != n) return accepted;
    if (head) {
      if (host::beforeResponse) host::beforeResponse();
      auto value = [&](std::string key) {
        auto begin = wire.find(key + ": ") + key.size() + 2;
        return wire.substr(begin, wire.find("\r\n", begin) - begin);
      };
      for (auto key : {"X-Relay-Status", "X-Relay-Headers"})
        host::trace.emplace_back(std::string("header:") + key + ":" + value(key));
      chunked = wire.find("Transfer-Encoding: chunked") != std::string::npos;
      host::trace.push_back("length:" + (chunked ? std::string("chunked") : value("Content-Length")));
      host::trace.push_back("response:200:" + value("Content-Type") + ":");
    } else if (!chunked) {
      host::trace.push_back("chunk:" + std::string(p, n));
    } else {
      pending.append(p, n);
      auto end = pending.find("\r\n");
      if (end == std::string::npos) return n;
      auto count = std::stoul(pending.substr(0, end), nullptr, 16);
      if (pending.size() == end + count + 4) {
        host::trace.push_back("chunk:" + pending.substr(end + 2, count));
        pending.clear();
      }
    }
    return n;
  }
  virtual size_t _currentClientWrite_P(PGM_P, size_t n) { return n; }
  std::vector<std::unique_ptr<RequestHandler>> handlers;
  void addHandler(RequestHandler* p) {
    handlers.emplace_back(p);
    for (const auto& [method, path] : registeredPaths) {
      assert(p->canHandle(*this, method, path));
      on(path, method, [this, method, path, p] { assert(p->handle(*this, method, path)); });
    }
  }
  String* _currentArgs = nullptr;
  String* _postArgs = nullptr;
  int _currentArgCount = 0, _postArgsLen = 0;
  std::map<std::string, String> headers;
  struct RequestArgument {
    String key;
    String& value;
    RequestArgument* next;
  };
  RequestArgument conditional{"If-None-Match", headers["If-None-Match"], nullptr};
  RequestArgument* _currentHeaders = &conditional;
  std::map<std::string, std::function<void()>> routes;
  std::map<std::string, String> args;
  String requestUri;
  String _hostHeader;
  Middleware::Function middleware;
  void addMiddleware(Middleware::Function fn) { middleware = std::move(fn); }
  HTTPMethod requestMethod = HTTP_GET;
  HTTPUpload part;
  bool uploadAvailable = true;
  String header(const char* name) const {
    auto it = headers.find(name);
    return it == headers.end() ? String{} : it->second;
  }
  void enableCORS(bool) { host::trace.emplace_back("cors"); }
  void on(const char* uri, HTTPMethod method, std::function<void()> handler, std::function<void()> = {}) {
    host::trace.push_back("route:" + std::to_string(method) + ":" + uri);
    routes[std::to_string(method) + ":" + uri] = std::move(handler);
  }
  std::function<void()> fallback;
  void onNotFound(std::function<void()> fn) {
    fallback = std::move(fn);
    host::trace.emplace_back("route:fallback");
  }
  void collectHeaders(const char* const* names, size_t n) {
    for (size_t i = 0; i < n; ++i) host::trace.push_back(std::string("collect-header:") + names[i]);
  }
  void addHandler(class WebDAVHandler* p);
  size_t clientContentLength() const { return 0; }
  static String urlDecode(const String& s) {
    String out;
    for (size_t i = 0; i < s.size(); ++i) {
      if (s[i] == '%' && i + 2 < s.size()) {
        const char hex[] = {s[i + 1], s[i + 2], 0};
        out += char(strtol(hex, nullptr, 16));
        i += 2;
      } else {
        out += s[i] == '+' ? ' ' : s[i];
      }
    }
    return out;
  }
  void begin() { host::trace.emplace_back("server-begin"); }
  void stop() { host::trace.emplace_back("server-stop"); }
  void handleClient() {
    host::trace.emplace_back("server-client");
    auto dispatch = std::move(host::httpDispatch);
    host::httpDispatch = {};  // A moved-from std::function need not be empty.
    if (dispatch) dispatch();
  }
  bool hasArg(const char* name) const { return args.count(name); }
  String arg(const char* name) const {
    if (host::fail("copy-argument")) return String(nullptr);
    auto it = args.find(name);
    return it == args.end() ? String{} : it->second;
  }
  String uri() const { return requestUri; }
  HTTPMethod method() const { return requestMethod; }
  HTTPUpload& upload() {
    if (!uploadAvailable) {
      std::cerr << "upload() accessed without a multipart file\n";
      std::abort();
    }
    return part;
  }
  NetworkClient client() const { return {}; }
  void setContentLength(size_t n) const {
    host::trace.push_back("length:" + (n == SIZE_MAX ? std::string("chunked") : std::to_string(n)));
  }
  void send(int code, const char* type, const String& body) const {
    if (host::beforeResponse) host::beforeResponse();
    host::trace.push_back("response:" + std::to_string(code) + ":" + type + ":" + body);
  }
  void sendContent(const String& body) const { host::trace.push_back("chunk:" + body); }
  void send(int code) const { send(code, "text/html", ""); }
  void send_P(int code, const char* type, const char* data, size_t n) const {
    if (host::beforeResponse) host::beforeResponse();
    if (host::chunkStaticBodies || n >= 32000) {
      host::trace.push_back("response-bytes:" + std::to_string(code) + ":" + type + ":" + std::to_string(n));
      for (size_t offset = 0; offset < n; offset += 2048) {
        host::trace.push_back("static-chunk:" + host::hex(reinterpret_cast<const uint8_t*>(data + offset),
                                                          std::min(size_t(2048), n - offset)));
      }
      return;
    }
    std::string hex;
    hex.reserve(n * 2);
    constexpr char digits[] = "0123456789abcdef";
    for (size_t i = 0; i < n; ++i) {
      auto c = static_cast<uint8_t>(data[i]);
      hex += digits[c >> 4];
      hex += digits[c & 15];
    }
    host::trace.push_back("response-hex:" + std::to_string(code) + ":" + type + ":" + hex);
  }
  void sendContent(const char* body, size_t n) const { host::trace.push_back("chunk:" + std::string(body, n)); }
  void sendHeader(const char* name, const String& value, bool = false) const {
    if (host::beforeResponse) host::beforeResponse();
    host::trace.push_back(std::string("header:") + name + ":" + value);
  }
};
enum WStype_t { WStype_DISCONNECTED, WStype_CONNECTED, WStype_TEXT, WStype_BIN };
#define WEBSOCKETS_SERVER_CLIENT_MAX 5
struct WebSocketsServer {
  bool clientIsConnected(uint8_t) const { return false; }
  void disconnect(uint8_t) {}
  static void* operator new(size_t size) { return ::operator new(size); }
  static void* operator new(size_t size, const std::nothrow_t&) noexcept {
    return host::fail("ws-alloc") ? nullptr : ::operator new(size, std::nothrow);
  }
  static void operator delete(void* ptr) noexcept { ::operator delete(ptr); }
  void sendTXT(uint8_t num, const uint8_t* data, size_t len) {
    sendTXT(num, String(reinterpret_cast<const char*>(data), len));
  }
  explicit WebSocketsServer(uint16_t = 81) {}
  void begin() { host::trace.emplace_back("ws-begin"); }
  void close() { host::trace.emplace_back("ws-close"); }
  void loop() { host::trace.emplace_back("ws-loop"); }
  void onEvent(void (*)(uint8_t, WStype_t, uint8_t*, size_t)) {}
  std::function<void(uint8_t, const String&)> onSend;
  void sendTXT(uint8_t num, const String& text) {
    host::trace.push_back("ws:" + std::to_string(num) + ":" + text);
    if (onSend) onSend(num, text);
  }
};
#undef htons
#undef htonl
namespace discovery {
struct sockaddr_in {
  int sin_family, sin_port;
  struct {
    int s_addr;
  } sin_addr;
};
using sockaddr = sockaddr_in;
using socklen_t = unsigned;
constexpr int AF_INET = 2, SOCK_DGRAM = 2, IPPROTO_UDP = 17, INADDR_ANY = 0, F_SETFL = 4, F_GETFL = 3, O_NONBLOCK = 4;
inline int htons(int n) { return n; }
inline int htonl(int n) { return n; }
inline int socket(int, int, int) {
  host::trace.emplace_back("udp-begin:8134");
  return host::fail("udp") ? -1 : 1;
}
inline int bind(int, sockaddr*, size_t) { return 0; }
inline int fcntl(int, int, int) { return 0; }
inline int close(int) {
  host::trace.emplace_back("udp-stop");
  return 0;
}
inline int recvfrom(int, uint8_t* out, size_t capacity, int, sockaddr*, socklen_t*) {
  const auto size = std::min(capacity, host::discoveryPacket.size());
  std::memcpy(out, host::discoveryPacket.data(), size);
  host::discoveryPacket.clear();
  return size;
}
inline void sendto(int, const char* bytes, size_t size, int, sockaddr*, size_t) {
  host::trace.emplace_back("udp-reply-begin");
  host::trace.push_back("udp-reply:" + host::hex(reinterpret_cast<const uint8_t*>(bytes), size));
  host::trace.emplace_back("udp-reply-end");
}
}  // namespace discovery

// These helpers are supplied from the repository source by the extractor.
namespace FsHelpers {
// Frozen pre-port HiddenItems.h table, for original-C++ oracle replays.
inline constexpr const char* HIDDEN_ITEMS[] = {"System Volume Information", "XTCache"};
std::string normalisePath(std::string_view path);
bool isSafePathComponent(std::string_view name);
bool checkFileExtension(std::string_view name, const char* extension);
inline bool hasEpubExtension(const String& name) { return checkFileExtension(name, ".epub"); }
}  // namespace FsHelpers
