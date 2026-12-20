#include "CrossPointWebServer.h"

#include <BoardConfig.h>
#include <BookKey.h>
#include <Crypto.h>
#include <DeviceSecret.h>
#include <FsHelpers.h>
#include <HalGPIO.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <I18n.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <MD5Builder.h>
#include <Memory.h>
#include <ResumableFetch.h>
#include <SecureHttpClient.h>
#include <Util.h>
#include <VectorFontSupport.h>
#include <WiFi.h>
#include <WolfsslCrypto.h>
#include <base64.h>
#include <esp_efuse.h>
#include <esp_efuse_table.h>
#include <fcntl.h>
#include <wolfssl/wolfcrypt/aes.h>
#include <wolfssl/wolfcrypt/hash.h>
#include <xp_web.h>

#include <algorithm>
#include <array>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <string_view>

#include "CrossPointSettings.h"
#include "FontInstaller.h"
#include "OpdsServerStore.h"
#include "ProtectedPaths.h"
#include "SdCardFontSystem.h"
#include "SettingsList.h"
#include "WebDAVHandler.h"
#include "WifiPowerSaveGuard.h"
#include "html/FilesPageHtml.generated.h"
#include "html/FontsPageHtml.generated.h"
#include "html/HomePageHtml.generated.h"
#include "html/PluginsPageHtml.generated.h"
#include "html/RunnerPageHtml.generated.h"
#include "html/SettingsPageHtml.generated.h"
#include "html/assets/crosspoint_iconSvg.generated.h"
#include "html/assets/iconsSvg.generated.h"
#include "html/assets/webCss.generated.h"
#include "html/js/epub_optimizerJs.generated.h"
#include "html/js/jszip_minJs.generated.h"
#include "html/js/plugin_hostJs.generated.h"
#include "util/BookCacheUtils.h"
#include "util/DictionaryRegistry.h"
#include "util/FirmwareIdentity.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"
#include "util/TaskWatchdog.h"
#include "util/UrlUtils.h"

// Shared compressed bytes, in the order used by web/server/device.rs.
struct WebPageBytes {
  XpWebText bytes;
  XpWebText etag;
  const char* mime;
};
extern "C" const WebPageBytes XP_WEB_PAGES[] = {
    {{reinterpret_cast<const uint8_t*>(HomePageHtml), sizeof(HomePageHtml)},
     {reinterpret_cast<const uint8_t*>(HomePageHtmlETag), std::char_traits<char>::length(HomePageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(FilesPageHtml), sizeof(FilesPageHtml)},
     {reinterpret_cast<const uint8_t*>(FilesPageHtmlETag), std::char_traits<char>::length(FilesPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(jszip_minJs), sizeof(jszip_minJs)},
     {reinterpret_cast<const uint8_t*>(jszip_minJsETag), std::char_traits<char>::length(jszip_minJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(webCss), sizeof(webCss)},
     {reinterpret_cast<const uint8_t*>(webCssETag), std::char_traits<char>::length(webCssETag)},
     "text/css"},
    {{reinterpret_cast<const uint8_t*>(iconsSvg), sizeof(iconsSvg)},
     {reinterpret_cast<const uint8_t*>(iconsSvgETag), std::char_traits<char>::length(iconsSvgETag)},
     "image/svg+xml"},
    {{reinterpret_cast<const uint8_t*>(crosspoint_iconSvg), sizeof(crosspoint_iconSvg)},
     {reinterpret_cast<const uint8_t*>(crosspoint_iconSvgETag), std::char_traits<char>::length(crosspoint_iconSvgETag)},
     "image/svg+xml"},
    {{reinterpret_cast<const uint8_t*>(epub_optimizerJs), sizeof(epub_optimizerJs)},
     {reinterpret_cast<const uint8_t*>(epub_optimizerJsETag), std::char_traits<char>::length(epub_optimizerJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(plugin_hostJs), sizeof(plugin_hostJs)},
     {reinterpret_cast<const uint8_t*>(plugin_hostJsETag), std::char_traits<char>::length(plugin_hostJsETag)},
     "application/javascript"},
    {{reinterpret_cast<const uint8_t*>(PluginsPageHtml), sizeof(PluginsPageHtml)},
     {reinterpret_cast<const uint8_t*>(PluginsPageHtmlETag), std::char_traits<char>::length(PluginsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(SettingsPageHtml), sizeof(SettingsPageHtml)},
     {reinterpret_cast<const uint8_t*>(SettingsPageHtmlETag), std::char_traits<char>::length(SettingsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(FontsPageHtml), sizeof(FontsPageHtml)},
     {reinterpret_cast<const uint8_t*>(FontsPageHtmlETag), std::char_traits<char>::length(FontsPageHtmlETag)},
     "text/html"},
    {{reinterpret_cast<const uint8_t*>(RunnerPageHtml), sizeof(RunnerPageHtml)},
     {reinterpret_cast<const uint8_t*>(RunnerPageHtmlETag), std::char_traits<char>::length(RunnerPageHtmlETag)},
     "text/html"},
};

namespace {
// Arduino's WebServer retains parsed request arguments until the next request.
// For JSON POSTs, that includes the complete "plain" body. Expose a narrowly
// scoped release operation so large request bodies do not remain resident
// between requests, and so outbound TLS can reuse that memory immediately.
class CrossPointHttpServer final : public WebServer {
 public:
  explicit CrossPointHttpServer(uint16_t port) : WebServer(port) {}

  bool matchesFileTag(const char* tag) const {
    for (auto* field = _currentHeaders; field; field = field->next) {
      if (field->key == "If-None-Match") return field->value == tag;
    }
    return false;
  }

  uint8_t minor() const { return _currentVersion; }
  bool relayWrite(XpWebText bytes) {
    return _currentClientWrite(reinterpret_cast<const char*>(bytes.data), bytes.len) == bytes.len &&
           _currentClient.connected();
  }

  void pump() {
    // The framework leaves the previous Host in place if the next request omits it.
    _hostHeader = "";
    handleClient();
  }

  bool foreignHost() const { return UrlUtils::isForeignHost(_hostHeader.c_str()); }

  void releaseRequestArguments() {
    if (_currentArgs) {
      delete[] _currentArgs;
      _currentArgs = nullptr;
    }
    _currentArgCount = 0;

    if (_postArgs) {
      delete[] _postArgs;
      _postArgs = nullptr;
    }
    _postArgsLen = 0;
  }

 protected:
  // NetworkClient::write gives up after ten seconds without progress and
  // returns a short count, but WebServer ignores it and writes the next chunk,
  // so a stalled reply blocks the server for minutes. Close the client instead:
  // later writes then fail at once and the handler soon returns.
  size_t _currentClientWrite(const char* b, const size_t l) override {
    return checkedWrite(l, WebServer::_currentClientWrite(b, l));
  }
  size_t _currentClientWrite_P(PGM_P b, const size_t l) override {
    return checkedWrite(l, WebServer::_currentClientWrite_P(b, l));
  }

 private:
  size_t checkedWrite(const size_t wanted, const size_t sent) {
    if (sent < wanted && _currentClient.connected()) {
      LOG_ERR("WEB", "Client stalled after %u of %u bytes, closing it", static_cast<unsigned>(sent),
              static_cast<unsigned>(wanted));
      _currentClient.stop();
    }
    return sent;
  }
};

void releaseRequestArguments(WebServer* server) {
  static_cast<CrossPointHttpServer*>(server)->releaseRequestArguments();
}

// Static pointer for WebSocket callback (WebSocketsServer requires C-style callback)
CrossPointWebServer* wsInstance = nullptr;
// millis() of each client's last event, 0 for a free slot.
uint32_t wsLastActivity[WEBSOCKETS_SERVER_CLIENT_MAX] = {};

// A client that vanishes mid-upload (phone asleep, Wi-Fi lost) would keep its
// slot and the upload lock until TCP gives up. Clients send START right after
// connecting and then data without pause, so close one that has sent nothing
// for two minutes; a browser runs timers in a hidden tab only once a minute.
// A ping heartbeat would not do: the Calibre plugin does not answer pings while
// it uploads.
constexpr uint32_t WS_IDLE_TIMEOUT_MS = 120000;

void closeIdleWsClients(WebSocketsServer& ws) {
  const uint32_t now = millis();
  for (uint8_t i = 0; i < WEBSOCKETS_SERVER_CLIENT_MAX; i++) {
    if (wsLastActivity[i] == 0) {
      // Time a new client from its first sight, so one that never finishes the
      // handshake (and so never raises an event) is closed too.
      if (ws.clientIsConnected(i)) wsLastActivity[i] = now;
    } else if (now - wsLastActivity[i] > WS_IDLE_TIMEOUT_MS && ws.clientIsConnected(i)) {
      LOG_INF("WS", "Client %u sent nothing for %u s, closing it", i, (unsigned)(WS_IDLE_TIMEOUT_MS / 1000));
      ws.disconnect(i);  // Its DISCONNECTED event frees the slot's time
    }
  }
}

// WebSocket upload state
HalFile wsUploadFile;
String wsUploadFileName;
String wsUploadPath;
XpWebWsUpload wsPolicy{.client = 255};
// sendTXT can synchronously report disconnection. Return it to Rust after the
// transport call so the live policy state handles it without reentrant loans.
bool wsSending = false;
bool wsSendDisconnected = false;

String wsLastCompleteName;

}  // namespace

// File listing page template - now using generated headers:
// - HomePageHtml (from html/HomePage.html)
// - FilesPageHeaderHtml (from html/FilesPageHeader.html)
// - FilesPageFooterHtml (from html/FilesPageFooter.html)
struct WebFileBridge {
  const CrossPointWebServer& owner;
  explicit WebFileBridge(const CrossPointWebServer& owner) : owner(owner) {}
  static_assert(CrossPointWebServer::UploadState::UPLOAD_BUFFER_SIZE == XP_WEB_BUFFER_CAPACITY);
  HalFile files[3];
  HalFile* borrowed = nullptr;
  CrossPointWebServer::UploadState* uploadState = nullptr;
  CrossPointWebServer::FontUploadState* fontState = nullptr;
  CrossPointWebServer::PluginFsUploadState* pluginState = nullptr;
  bool websocket = false;
  String argument;
  NetworkClient client;
  std::unique_ptr<uint8_t[]> streamBuffer;

  static XpWebText span(const String& value) {
    return {reinterpret_cast<const uint8_t*>(value.c_str()), value.length()};
  }
  static XpWebText span(const std::string& value) {
    return {reinterpret_cast<const uint8_t*>(value.c_str()), value.size()};
  }
  static void sendJsonLiteral(void* ctx, uint16_t status, const char* json) {
    self(ctx).owner.server->send(status, "application/json", json);
  }
  static XpWebText requestHeader(void* ctx, const char* name) {
    auto& b = self(ctx);
    b.argument = b.owner.server->header(name);
    return span(b.argument);
  }
  static void sendAsset(void* ctx, XpWebText asset, const char* type) {
    self(ctx).owner.server->send_P(200, type, reinterpret_cast<const char*>(asset.data), asset.len);
  }
  static String string(const XpWebText value) { return String(reinterpret_cast<const char*>(value.data), value.len); }
  static WebFileBridge& self(void* ctx) { return *static_cast<WebFileBridge*>(ctx); }
  static void route(const CrossPointWebServer& owner, XpWebRoute route) {
    WebFileBridge bridge{owner};
    xp_web_files(&bridge, &services, route);
  }
  String& text(uint32_t field) {
    switch (static_cast<XpWebStoredText>(field)) {
      case XP_WEB_UPLOAD_NAME:
        return uploadState->fileName;
      case XP_WEB_UPLOAD_PATH:
        return uploadState->path;
      case XP_WEB_UPLOAD_STAGE:
        return uploadState->stagedPath;
      case XP_WEB_UPLOAD_ERROR:
        return uploadState->error;
      case XP_WEB_WS_NAME:
        return wsUploadFileName;
      case XP_WEB_WS_PATH:
        return wsUploadPath;
      case XP_WEB_WS_COMPLETE_NAME:
        return wsLastCompleteName;
      case XP_WEB_FONT_FAMILY:
      case XP_WEB_FONT_PATH:
      case XP_WEB_PLUGIN_PATH:
      case XP_WEB_PLUGIN_TMP:
        break;
    }
    return argument;
  }
  static void stream(const CrossPointWebServer& owner, HalFile& file) {
    WebFileBridge bridge(owner);
    bridge.borrowed = &file;
    xp_web_stream(&bridge, &services);
  }
  static void http(const CrossPointWebServer&, CrossPointWebServer::UploadState&, uint32_t);
  static void ws(const CrossPointWebServer&, uint8_t, uint32_t, uint8_t*, size_t);
  static void page(const CrossPointWebServer&, XpWebPage);
  static const XpWebTransfers transfers;
  static const XpWebServices services;
};

const XpWebServices WebFileBridge::services = {
    .argument = [](void* ctx, const char* key) -> XpWebText {
      auto& b = self(ctx);
      if (!key) {
        b.argument = static_cast<const char*>(nullptr);
        return {nullptr, 0};
      }
      if (!*key)
        b.argument = b.owner.server->uri();
      else if (b.uploadState && strcmp(key, "path") == 0) {
        if (!b.owner.server->hasArg(key)) return {reinterpret_cast<const uint8_t*>("/"), 1};
        String path = b.owner.server->arg(key);
        if (!path.c_str()) return {nullptr, 0};
        b.argument = std::move(path);
      } else if (b.owner.server->hasArg(key))
        b.argument = b.owner.server->arg(key);
      else
        return {nullptr, 0};
      return span(b.argument);
    },
    .send =
        [](void* ctx, uint16_t code, const char* type, XpWebText body) {
          auto& server = self(ctx).owner.server;
          String response = string(body);
          if (response.length() != body.len && strcmp(type, "application/json") == 0) {
            LOG_ERR("WEB", "OOM: JSON response");
            server->send(503, "application/json", "{\"error\":\"out of memory\"}");
            return;
          }
          server->send(code, type, response);
        },
    .header =
        [](void* ctx, const char* name, XpWebText value) {
          self(ctx).owner.server->sendHeader(name, string(value), strcmp(name, "Location") == 0);
        },
    .chunk =
        [](void* ctx, XpWebText value) {
          self(ctx).owner.server->sendContent(reinterpret_cast<const char*>(value.data), value.len);
        },
    .length = [](void* ctx, size_t size) { self(ctx).owner.server->setContentLength(size); },
    .io = [](void* ctx, uint32_t operation, uint32_t slot, const char* path, uint8_t* data, size_t length) -> size_t {
      auto& b = self(ctx);
      if (slot >= 3) return 0;
      auto& file = slot == 0 && b.borrowed ? *b.borrowed : b.files[slot];
      switch (static_cast<XpWebIo>(operation)) {
        case XP_WEB_IS_DIRECTORY_PATH:
          return Storage.isDirectory(path);
        case XP_WEB_EXISTS:
          return Storage.exists(path);
        case XP_WEB_OPEN:
          file = Storage.open(path);
          return static_cast<bool>(file);
        case XP_WEB_CLOSE:
          return file.close();
        case XP_WEB_IS_OPEN:
          return static_cast<bool>(file);
        case XP_WEB_IS_DIR:
          return file.isDirectory();
        case XP_WEB_SIZE:
          return file.size();
        case XP_WEB_NEXT:
          b.files[2] = file.openNextFile();
          return static_cast<bool>(b.files[2]);
        case XP_WEB_NAME:
          return file.getName(reinterpret_cast<char*>(data), length);
        case XP_WEB_READ:
          return static_cast<size_t>(file.read(data, length));
        case XP_WEB_WRITE:
          return file.write(data, length);
        case XP_WEB_MKDIR:
          return Storage.mkdir(path);
        case XP_WEB_REMOVE:
          return Storage.remove(path);
        case XP_WEB_RMDIR:
          return Storage.rmdir(path);
        case XP_WEB_CLIENT_WRITE:
          return b.client.write(data, length);
        case XP_WEB_CLIENT_CLEAR:
          b.client.clear();
          return 0;
        case XP_WEB_CREATE:
          if (b.uploadState) {
            file = Storage.createExclusive(path);
            return static_cast<bool>(file);
          }
          return Storage.openFileForWrite(b.pluginState ? "PLG" : b.websocket ? "WS" : "WEB", path, file);
        case XP_WEB_AVAILABLE:
          return file.available();
        case XP_WEB_ENSURE_DIR:
          Storage.ensureDirectoryExists(path);
          return 0;
        case XP_WEB_REPLACE:
          return Storage.replaceFile(path, reinterpret_cast<const char*>(data));
        case XP_WEB_OPEN_APPEND:
          file = Storage.open(path, O_RDWR | O_AT_END);
          return static_cast<bool>(file);
        case XP_WEB_FLUSH:
          file.flush();
          return 0;
        case XP_WEB_CREATE_PLUGIN:
          return Storage.openFileForWrite("PLG", path, file);
        case XP_WEB_OPEN_READ:
          return Storage.openFileForRead("WEB", path, file);
      }
      return 0;
    },
    .sensitive = [](void*, const char* path) { return protectedpaths::isSensitivePath(path); },
    .book =
        [](void*, uint32_t operation, const char* path, const char* target) {
          switch (static_cast<XpWebBook>(operation)) {
            case XP_WEB_CACHE:
              clearBookCache(path);
              return true;
            case XP_WEB_REMOVE_BOOK:
              return removeBookFile(path);
            case XP_WEB_BOOK_MOVED:
              sleepImageChanged(target);
              return true;
            case XP_WEB_LIBRARY_BOOK:
              sleepImageChanged(path);
              if (library::isLibraryBookFile(path)) library::markLibraryIndexDirty();
              return true;
          }
          return false;
        },
    .buffer = [](void* ctx, bool allocate) -> uint8_t* {
      auto& b = self(ctx);
      auto& buffer = b.fontState ? b.fontState->buffer : b.uploadState ? b.uploadState->buffer : b.streamBuffer;
      if (allocate && !b.uploadState && !b.fontState) b.client = b.owner.server->client();
      if (allocate)
        buffer = makeUniqueNoThrow<uint8_t[]>(XP_WEB_BUFFER_CAPACITY);
      else
        buffer.reset();
      return buffer.get();
    },
    .watchdog = [](void*) { resetTaskWatchdogIfSubscribed(); },
    .yield = [](void*) { yield(); },
    .flags = [](void* ctx) -> uint32_t {
      const auto& b = self(ctx);
      return (b.owner.apMode ? 1u : 0u) | (b.owner.server && b.owner.server->method() == HTTP_OPTIONS ? 2u : 0u) |
             (SETTINGS.showHiddenFiles ? 4u : 0u) | (b.owner.running && b.owner.server ? 8u : 0u) |
             (b.owner.server && b.owner.server->client().connected() ? 16u : 0u) | (SETTINGS.pluginsEnabled ? 32u : 0u);
    },
    .diagnostic =
        [](void*, uint32_t event, XpWebText a, XpWebText b) {
          const char* x = reinterpret_cast<const char*>(a.data);
          const char* y = reinterpret_cast<const char*>(b.data);
          switch (static_cast<XpWebDiagnostic>(event)) {
            case XP_WEB_LIST_OPEN:
              LOG_DBG("WEB", "Failed to open directory: %.*s", int(a.len), x);
              break;
            case XP_WEB_LIST_NOT_DIR:
              LOG_DBG("WEB", "Not a directory: %.*s", int(a.len), x);
              break;
            case XP_WEB_LIST_SCAN:
              LOG_DBG("WEB", "Scanning files in: %.*s", int(a.len), x);
              break;
            case XP_WEB_LIST_DONE:
              LOG_DBG("WEB", "Served file listing page for path: %.*s", int(a.len), x);
              break;
            case XP_WEB_STREAM_OOM:
              LOG_ERR("WEB", "OOM: %u byte stream buffer", 4096u);
              break;
            case XP_WEB_FOLDER_UNSAFE:
              LOG_DBG("WEB", "Rejected unsafe folder name: %.*s", int(a.len), x);
              break;
            case XP_WEB_FOLDER_PROTECTED:
              LOG_DBG("WEB", "Rejected protected folder name: %.*s", int(a.len), x);
              break;
            case XP_WEB_FOLDER_CREATE:
              LOG_DBG("WEB", "Creating folder: %.*s", int(a.len), x);
              break;
            case XP_WEB_FOLDER_DONE:
              LOG_DBG("WEB", "Folder created successfully: %.*s", int(a.len), x);
              break;
            case XP_WEB_FOLDER_FAILED:
              LOG_DBG("WEB", "Failed to create folder: %.*s", int(a.len), x);
              break;
            case XP_WEB_RENAME_DONE:
              LOG_DBG("WEB", "Renamed file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
              break;
            case XP_WEB_RENAME_FAILED:
              LOG_ERR("WEB", "Failed to rename file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
              break;
            case XP_WEB_MOVE_DONE:
              LOG_DBG("WEB", "Moved file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
              break;
            case XP_WEB_MOVE_FAILED:
              LOG_ERR("WEB", "Failed to move file: %.*s -> %.*s", int(a.len), x, int(b.len), y);
              break;
            case XP_WEB_ROOT_PAGE:
              LOG_DBG("WEB", "Served root page");
              break;
            case XP_WEB_JSZIP_PAGE:
              LOG_DBG("WEB", "Served jszip.min.js");
              break;
            case XP_WEB_OOM:
              LOG_ERR("WEB", "OOM: web file request");
              break;
          }
        },
    .memory_error = [](void*) { return tr(STR_MEMORY_ERROR); }};

// Discovery uses a plain socket: NetworkUDP keeps a 1,460-byte send buffer
// while it is open, for a reply of a few dozen bytes.
void CrossPointWebServer::openDiscoverySocket() {
  if (discoverySocket >= 0) return;
  const int fd = socket(AF_INET, SOCK_DGRAM, IPPROTO_UDP);
  if (fd < 0) return;
  sockaddr_in addr = {};
  addr.sin_family = AF_INET;
  addr.sin_port = htons(8134);
  addr.sin_addr.s_addr = htonl(INADDR_ANY);
  if (bind(fd, reinterpret_cast<sockaddr*>(&addr), sizeof(addr)) < 0 ||
      fcntl(fd, F_SETFL, fcntl(fd, F_GETFL, 0) | O_NONBLOCK) < 0) {
    close(fd);
    return;
  }
  discoverySocket = fd;
}

void CrossPointWebServer::closeDiscoverySocket() {
  if (discoverySocket < 0) return;
  close(discoverySocket);
  discoverySocket = -1;
}

struct WebLifeBridge {
  CrossPointWebServer& owner;
  sockaddr_in peer{};
  static WebLifeBridge& self(void* ctx) { return *static_cast<WebLifeBridge*>(ctx); }
  static const XpWebLifeServices services;
  static void run(CrossPointWebServer& owner, XpWebLifeAction action) {
    WebLifeBridge bridge{owner, {}};
    xp_web_lifecycle(&bridge, &services, &owner, action, owner.wsPort);
  }
};
const XpWebLifeServices WebLifeBridge::services = {
    .operation = [](void* ctx, XpWebLifeOp op) -> uintptr_t {
      auto& o = self(ctx).owner;
      switch (op) {
        case XP_WEB_LIFE_NETWORK_MODE: {
          return WiFi.getMode();
        }
        case XP_WEB_LIFE_STA_CONNECTED: {
          return WiFi.status() == WL_CONNECTED;
        }
        case XP_WEB_LIFE_HTTP_PRESENT: {
          return bool(o.server);
        }
        case XP_WEB_LIFE_WS_PRESENT: {
          return bool(o.wsServer);
        }
        case XP_WEB_LIFE_WS_ACTIVE: {
          return wsPolicy.active;
        }
        case XP_WEB_LIFE_WS_FILE: {
          return bool(wsUploadFile);
        }
        case XP_WEB_LIFE_ALLOCATE_HTTP: {
          o.server.reset(new CrossPointHttpServer(o.port));
          break;
        }
        case XP_WEB_LIFE_WIFI_AWAKE: {
          WiFi.setSleep(false);
          WiFi.setAutoReconnect(true);
          break;
        }
        case XP_WEB_LIFE_REGISTER: {
          o.registerRoutes();
          break;
        }
        case XP_WEB_LIFE_HTTP_BEGIN: {
          o.server->begin();
          break;
        }
        case XP_WEB_LIFE_ALLOCATE_WS: {
          o.wsServer.reset(new WebSocketsServer(o.wsPort));
          wsInstance = &o;
          break;
        }
        case XP_WEB_LIFE_RESTART_WS: {
          o.wsServer.reset(new (std::nothrow) WebSocketsServer(o.wsPort));
          return bool(o.wsServer);
        }
        case XP_WEB_LIFE_WS_BEGIN: {
          std::fill(std::begin(wsLastActivity), std::end(wsLastActivity), 0);
          o.wsServer->begin();
          o.wsServer->onEvent(CrossPointWebServer::wsEventCallback);
          break;
        }
        case XP_WEB_LIFE_UDP_BEGIN: {
          o.openDiscoverySocket();
          return o.discoverySocket >= 0;
        }
        case XP_WEB_LIFE_UDP_STOP: {
          o.closeDiscoverySocket();
          break;
        }
        case XP_WEB_LIFE_WS_CLOSE: {
          o.wsServer->close();
          o.wsServer.reset();
          break;
        }
        case XP_WEB_LIFE_WS_DETACH: {
          wsInstance = nullptr;
          break;
        }
        case XP_WEB_LIFE_ABORT_WS: {
          o.abortWsUpload("WEB");
          break;
        }
        case XP_WEB_LIFE_DELAY20: {
          delay(20);
          break;
        }
        case XP_WEB_LIFE_DELAY10: {
          delay(10);
          break;
        }
        case XP_WEB_LIFE_HTTP_STOP: {
          o.server->stop();
          break;
        }
        case XP_WEB_LIFE_HTTP_DELETE: {
          o.server.reset();
          break;
        }
        case XP_WEB_LIFE_HTTP_PUMP: {
          // WebServer parses all parts and sends the POST response within one pump.
          o.upload.requestFailed = false;
          o.upload.policy.success = false;
          static_cast<CrossPointHttpServer*>(o.server.get())->pump();
          releaseRequestArguments(o.server.get());
          break;
        }
        case XP_WEB_LIFE_WS_PUMP: {
          o.wsServer->loop();
          closeIdleWsClients(*o.wsServer);
          break;
        }
        case XP_WEB_LIFE_CLOCK: {
          return millis();
        }
      }
      return 0;
    },
    .diagnostic =
        [](void* ctx, XpWebLifeLog event, uint32_t value) {
          auto& o = self(ctx).owner;
          switch (event) {
            case XP_WEB_LIFE_LOG_ALREADY_RUNNING: {
              LOG_DBG("WEB", "Web server already running");
              break;
            }
            case XP_WEB_LIFE_LOG_NO_NETWORK: {
              LOG_DBG("WEB", "Cannot start webserver - no valid network (mode=%d, status=%d)", int(value),
                      WiFi.status());
              break;
            }
            case XP_WEB_LIFE_LOG_BEFORE_BEGIN: {
              LOG_DBG("WEB", "[MEM] Free heap before begin: %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_NETWORK: {
              LOG_DBG("WEB", "Network mode: %s", o.apMode ? "AP" : "STA");
              break;
            }
            case XP_WEB_LIFE_LOG_CREATE_HTTP: {
              LOG_DBG("WEB", "Creating web server on port %d...", o.port);
              break;
            }
            case XP_WEB_LIFE_LOG_AFTER_ALLOCATE: {
              LOG_DBG("WEB", "[MEM] Free heap after WebServer allocation: %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_HTTP_OOM: {
              LOG_ERR("WEB", "Failed to create WebServer!");
              break;
            }
            case XP_WEB_LIFE_LOG_START_WS: {
              LOG_DBG("WEB", "Starting WebSocket server on port %d...", o.wsPort);
              break;
            }
            case XP_WEB_LIFE_LOG_WS_STARTED: {
              LOG_DBG("WEB", "WebSocket server started");
              break;
            }
            case XP_WEB_LIFE_LOG_DISCOVERY: {
              LOG_DBG("WEB", "Discovery UDP %s on port %d", o.udpActive ? "enabled" : "failed", 8134);
              break;
            }
            case XP_WEB_LIFE_LOG_STARTED: {
              LOG_DBG("WEB", "Web server started on port %d", o.port);
              break;
            }
            case XP_WEB_LIFE_LOG_ADDRESSES: {
              const String ipAddr = o.apMode ? WiFi.softAPIP().toString() : WiFi.localIP().toString();
              LOG_DBG("WEB", "Access at http://%s/", ipAddr.c_str());
              LOG_DBG("WEB", "WebSocket at ws://%s:%d/", ipAddr.c_str(), o.wsPort);
              break;
            }
            case XP_WEB_LIFE_LOG_AFTER_BEGIN: {
              LOG_DBG("WEB", "[MEM] Free heap after server.begin(): %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_SUSPENDED: {
              LOG_DBG("WEB", "Transfer services suspended, heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
                      (unsigned)ESP.getMaxAllocHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_RESTART_OOM: {
              LOG_ERR("WEB", "OOM: WebSocket server restart");
              break;
            }
            case XP_WEB_LIFE_LOG_RESUMED: {
              LOG_DBG("WEB", "Transfer services resumed, heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
                      (unsigned)ESP.getMaxAllocHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_ALREADY_STOPPED: {
              LOG_DBG("WEB", "stop() called but already stopped (running=%d, server=%p)", o.running, o.server.get());
              break;
            }
            case XP_WEB_LIFE_LOG_STOPPING: {
              LOG_DBG("WEB", "STOP INITIATED - setting running=false first");
              break;
            }
            case XP_WEB_LIFE_LOG_BEFORE_STOP: {
              LOG_DBG("WEB", "[MEM] Free heap before stop: %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_WS_STOPPING: {
              LOG_DBG("WEB", "Stopping WebSocket server...");
              break;
            }
            case XP_WEB_LIFE_LOG_WS_STOPPED: {
              LOG_DBG("WEB", "WebSocket server stopped");
              break;
            }
            case XP_WEB_LIFE_LOG_AFTER_STOP: {
              LOG_DBG("WEB", "[MEM] Free heap after server->stop(): %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_DELETED: {
              LOG_DBG("WEB", "Web server stopped and deleted");
              break;
            }
            case XP_WEB_LIFE_LOG_AFTER_DELETE: {
              LOG_DBG("WEB", "[MEM] Free heap after delete server: %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_FINAL: {
              LOG_DBG("WEB", "[MEM] Free heap final: %d bytes", ESP.getFreeHeap());
              break;
            }
            case XP_WEB_LIFE_LOG_NULL_HTTP: {
              LOG_DBG("WEB", "WARNING: handleClient called with null server!");
              break;
            }
            case XP_WEB_LIFE_LOG_ACTIVE: {
              LOG_DBG("WEB", "handleClient active, server running on port %d", o.port);
              break;
            }
          }
        },
    .read_packet = [](void* ctx, uint8_t* bytes, size_t cap) -> int32_t {
      auto& b = self(ctx);
      socklen_t size = sizeof(b.peer);
      return recvfrom(b.owner.discoverySocket, bytes, cap, 0, reinterpret_cast<sockaddr*>(&b.peer), &size);
    },
    .hostname = [](void*) -> XpWebText {
      const char* name = WiFi.getHostname();
      return {reinterpret_cast<const uint8_t*>(name), name ? strlen(name) : 0};
    },
    .reply =
        [](void* ctx, XpWebText prefix, XpWebText host, XpWebText suffix) {
          auto& b = self(ctx);
          char message[96];
          const int len = snprintf(message, sizeof(message), "%.*s%.*s%.*s", static_cast<int>(prefix.len), prefix.data,
                                   static_cast<int>(host.len), host.data, static_cast<int>(suffix.len), suffix.data);
          if (len <= 0) return;
          sendto(b.owner.discoverySocket, message, std::min(static_cast<size_t>(len), sizeof(message) - 1), 0,
                 reinterpret_cast<sockaddr*>(&b.peer), sizeof(b.peer));
        }};
void CrossPointWebServer::begin() { WebLifeBridge::run(*this, XP_WEB_BEGIN); }
void CrossPointWebServer::stop() { WebLifeBridge::run(*this, XP_WEB_STOP); }
void CrossPointWebServer::handleClient() { WebLifeBridge::run(*this, XP_WEB_PUMP); }
void CrossPointWebServer::suspendTransferServices() { WebLifeBridge::run(*this, XP_WEB_SUSPEND); }
void CrossPointWebServer::resumeTransferServices() { WebLifeBridge::run(*this, XP_WEB_RESUME); }

CrossPointWebServer::CrossPointWebServer() : XpWebLifecycle{} {}

CrossPointWebServer::~CrossPointWebServer() { stop(); }

class CrossPointWebServer::RouteHandler final : public RequestHandler {
 public:
  explicit RouteHandler(CrossPointWebServer& owner) : owner_(owner) {}

  bool canHandle(WebServer&, const HTTPMethod method, const String& uri) override {
    return find(method, uri) != nullptr;
  }
  bool canUpload(WebServer&, const String& uri) override {
    const Route* route = find(HTTP_POST, uri);
    return route && route->upload;
  }
  bool handle(WebServer&, const HTTPMethod method, const String& uri) override {
    const Route* route = find(method, uri);
    if (!route) return false;
    route->handle(owner_);
    return true;
  }
  void upload(WebServer&, const String& uri, HTTPUpload&) override {
    const Route* route = find(HTTP_POST, uri);
    if (route && route->upload) route->upload(owner_);
  }

 private:
  using Action = void (*)(CrossPointWebServer&);
  struct Route {
    const char* path;
    HTTPMethod method;
    Action handle;
    Action upload;  // Multipart file parts, or nullptr
  };

  static const Route* find(const HTTPMethod method, const String& uri) {
    using S = CrossPointWebServer;
    static constexpr Route ROUTES[] = {
        {"/", HTTP_GET, [](S& s) { s.handleRoot(); }, nullptr},
        {"/files", HTTP_GET, [](S& s) { s.handleFileList(); }, nullptr},
        {"/js/jszip.min.js", HTTP_GET, [](S& s) { s.handleJszip(); }, nullptr},
        {"/js/epub-optimizer.js", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_EPUB_OPTIMIZER); }, nullptr},
        {"/js/plugin-host.js", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_PLUGIN_HOST); }, nullptr},
        {"/assets/web.css", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_CSS); }, nullptr},
        {"/assets/icons.svg", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_ICONS); }, nullptr},
        {"/assets/crosspoint-icon.svg", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_ICON); }, nullptr},
        {"/api/status", HTTP_GET, [](S& s) { s.handleStatus(); }, nullptr},
        {"/api/files", HTTP_GET, [](S& s) { s.handleFileListData(); }, nullptr},
        {"/download", HTTP_GET, [](S& s) { s.handleDownload(); }, nullptr},
        {"/upload", HTTP_POST, [](S& s) { s.handleUploadPost(s.upload); }, [](S& s) { s.handleUpload(s.upload); }},
        {"/mkdir", HTTP_POST, [](S& s) { s.handleCreateFolder(); }, nullptr},
        {"/rename", HTTP_POST, [](S& s) { s.handleRename(); }, nullptr},
        {"/move", HTTP_POST, [](S& s) { s.handleMove(); }, nullptr},
        {"/delete", HTTP_POST, [](S& s) { s.handleDelete(); }, nullptr},
        {"/settings", HTTP_GET, [](S& s) { s.handleSettingsPage(); }, nullptr},
        {"/api/settings", HTTP_GET, [](S& s) { s.handleGetSettings(); }, nullptr},
        {"/api/settings", HTTP_POST, [](S& s) { s.handlePostSettings(); }, nullptr},
        {"/fonts", HTTP_GET, [](S& s) { s.handleFontsPage(); }, nullptr},
        {"/api/fonts", HTTP_GET, [](S& s) { s.handleFontList(); }, nullptr},
        {"/api/fonts/upload", HTTP_POST, [](S& s) { s.handleFontUpload(); }, [](S& s) { s.handleFontUploadData(); }},
        {"/api/fonts/delete", HTTP_POST, [](S& s) { s.handleFontDelete(); }, nullptr},
        {"/api/opds", HTTP_GET, [](S& s) { s.handleGetOpdsServers(); }, nullptr},
        {"/api/opds", HTTP_POST, [](S& s) { s.handlePostOpdsServer(); }, nullptr},
        {"/api/opds/delete", HTTP_POST, [](S& s) { s.handleDeleteOpdsServer(); }, nullptr},
        {"/api/plugins", HTTP_GET, [](S& s) { s.handlePluginList(); }, nullptr},
        {"/plugin", HTTP_GET, [](S& s) { s.handlePluginFile(); }, nullptr},
        {"/plugins", HTTP_GET, [](S& s) { WebFileBridge::page(s, XP_WEB_PAGE_PLUGINS); }, nullptr},
        {"/plugins-run", HTTP_GET, [](S& s) { s.handlePluginRunnerPage(); }, nullptr},
        {"/api/plugin-jobs", HTTP_POST, [](S& s) { s.handlePluginJobSubmit(); }, nullptr},
        {"/api/plugin-jobs/claim", HTTP_GET, [](S& s) { s.handlePluginJobClaim(); }, nullptr},
        {"/api/plugin-jobs/complete", HTTP_POST, [](S& s) { s.handlePluginJobComplete(); }, nullptr},
        {"/api/plugin-jobs/status", HTTP_GET, [](S& s) { s.handlePluginJobStatus(); }, nullptr},
        {"/api/relay", HTTP_POST, [](S& s) { s.handleRelay(); }, nullptr},
        {"/api/crypto", HTTP_POST, [](S& s) { s.handleCrypto(); }, nullptr},
        {"/api/fetch", HTTP_POST, [](S& s) { s.handleFetch(); }, nullptr},
        {"/api/book-key", HTTP_POST, [](S& s) { s.handleBookKey(); }, nullptr},
        {"/api/plugin-fs", HTTP_POST, [](S& s) { s.handlePluginFs(); }, [](S& s) { s.handlePluginFsUpload(); }},
        {"/api/wifi", HTTP_GET, [](S& s) { s.handleGetWifiNetworks(); }, nullptr},
        {"/api/wifi", HTTP_POST, [](S& s) { s.handlePostWifiNetwork(); }, nullptr},
        {"/api/wifi/delete", HTTP_POST, [](S& s) { s.handleDeleteWifiNetwork(); }, nullptr},
    };
    for (const Route& route : ROUTES) {
      if (route.method == method && uri == route.path) return &route;
    }
    return nullptr;
  }

  CrossPointWebServer& owner_;
};

void CrossPointWebServer::registerRoutes() {
  // Add Access-Control-Allow-* headers to every response so web-based clients
  // and PWAs on other origins can use the HTTP API. Preflight OPTIONS requests
  // are answered in handleNotFound().
  server->enableCORS(true);
  if (apMode) {
    server->addMiddleware([](WebServer& request, Middleware::Callback next) {
      if ((request.method() != HTTP_GET && request.method() != HTTP_HEAD) ||
          !static_cast<CrossPointHttpServer&>(request).foreignHost()) {
        return next();
      }
      request.sendHeader("Location", "http://" + WiFi.softAPIP().toString() + "/", true);
      request.send(302, "text/plain", "");
      return true;
    });
  }

  // Setup routes
  LOG_DBG("WEB", "Setting up routes...");
  server->addHandler(new RouteHandler(*this));
  server->onNotFound([this] { handleNotFound(); });
  LOG_DBG("WEB", "[MEM] Free heap after route setup: %d bytes", ESP.getFreeHeap());

  // Collect WebDAV headers and register handler
  // If-None-Match is collected so the static-page handlers can answer conditional GETs with 304
  const char* collectedHeaders[] = {"Depth",      "Destination", "Overwrite",    "If",
                                    "Lock-Token", "Timeout",     "If-None-Match"};
  server->collectHeaders(collectedHeaders, 7);
  server->addHandler(new WebDAVHandler());  // Note: WebDAVHandler will be deleted by WebServer when server is stopped
  LOG_DBG("WEB", "WebDAV handler initialized");
}
bool CrossPointWebServer::dropUploadIfCancelled() const {
  if (!uploadCancelCheck || !uploadCancelCheck()) return false;
  // WebServer's next read of the body then fails and it raises UPLOAD_FILE_ABORTED.
  server->client().stop();
  return true;
}

void CrossPointWebServer::abortWsUpload(const char*) { WebFileBridge::ws(*this, 255, 4, nullptr, 0); }

CrossPointWebServer::WsUploadStatus CrossPointWebServer::getWsUploadStatus() const {
  WsUploadStatus status;
  status.inProgress = wsPolicy.active;
  status.received = wsPolicy.received;
  status.total = wsPolicy.total;
  status.filename = wsUploadFileName.c_str();
  status.lastCompleteName = wsLastCompleteName.c_str();
  status.lastCompleteSize = wsPolicy.complete_size;
  status.lastCompleteAt = wsPolicy.completed_at;
  return status;
}

void WebFileBridge::page(const CrossPointWebServer& owner, XpWebPage page) {
  static const XpWebAsset assets[] = {
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(HomePageHtml), sizeof(HomePageHtml)},
       {reinterpret_cast<const uint8_t*>(HomePageHtmlETag), strlen(HomePageHtmlETag)},
       "text/html"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(FilesPageHtml), sizeof(FilesPageHtml)},
       {reinterpret_cast<const uint8_t*>(FilesPageHtmlETag), strlen(FilesPageHtmlETag)},
       "text/html"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(jszip_minJs), sizeof(jszip_minJs)},
       {reinterpret_cast<const uint8_t*>(jszip_minJsETag), strlen(jszip_minJsETag)},
       "application/javascript"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(webCss), sizeof(webCss)},
       {reinterpret_cast<const uint8_t*>(webCssETag), strlen(webCssETag)},
       "text/css"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(iconsSvg), sizeof(iconsSvg)},
       {reinterpret_cast<const uint8_t*>(iconsSvgETag), strlen(iconsSvgETag)},
       "image/svg+xml"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(crosspoint_iconSvg), sizeof(crosspoint_iconSvg)},
       {reinterpret_cast<const uint8_t*>(crosspoint_iconSvgETag), strlen(crosspoint_iconSvgETag)},
       "image/svg+xml"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(epub_optimizerJs), sizeof(epub_optimizerJs)},
       {reinterpret_cast<const uint8_t*>(epub_optimizerJsETag), strlen(epub_optimizerJsETag)},
       "application/javascript"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(plugin_hostJs), sizeof(plugin_hostJs)},
       {reinterpret_cast<const uint8_t*>(plugin_hostJsETag), strlen(plugin_hostJsETag)},
       "application/javascript"},
      {requestHeader,
       sendAsset,
       {reinterpret_cast<const uint8_t*>(PluginsPageHtml), sizeof(PluginsPageHtml)},
       {reinterpret_cast<const uint8_t*>(PluginsPageHtmlETag), strlen(PluginsPageHtmlETag)},
       "text/html"},
  };
  WebFileBridge bridge(owner);
  xp_web_page(&bridge, &services, assets, sizeof(assets) / sizeof(assets[0]), page);
}
void CrossPointWebServer::handleRoot() const { WebFileBridge::page(*this, XP_WEB_PAGE_HOME); }
void CrossPointWebServer::handleJszip() const { WebFileBridge::page(*this, XP_WEB_PAGE_JSZIP); }

void CrossPointWebServer::handleNotFound() const { WebFileBridge::route(*this, XP_WEB_NOT_FOUND); }

struct WebStatusBridge {
  const CrossPointWebServer& owner;
  String argument;
  explicit WebStatusBridge(const CrossPointWebServer& owner) : owner(owner) {}
  static WebStatusBridge& self(void* ctx) { return *static_cast<WebStatusBridge*>(ctx); }
  static const XpWebStatusServices services;
};
const XpWebStatusServices WebStatusBridge::services = {
    .read = [](void* ctx, XpWebStatusText field, bool ap) -> XpWebText {
      auto& b = self(ctx);
      switch (field) {
        case XP_WEB_STATUS_VERSION:
          return {reinterpret_cast<const uint8_t*>(CROSSPOINT_VERSION), strlen(CROSSPOINT_VERSION)};
        case XP_WEB_STATUS_FAMILY:
          return {reinterpret_cast<const uint8_t*>(firmwareidentity::FAMILY), strlen(firmwareidentity::FAMILY)};
        case XP_WEB_STATUS_CAPABILITIES:
          return {reinterpret_cast<const uint8_t*>(firmwareidentity::PLUGIN_CAPABILITIES),
                  strlen(firmwareidentity::PLUGIN_CAPABILITIES)};
        case XP_WEB_STATUS_PLUGIN:
          b.argument = b.owner.server->arg("plugin");
          return WebFileBridge::span(b.argument);
        case XP_WEB_STATUS_IP:
          b.argument = ap ? WiFi.softAPIP().toString() : WiFi.localIP().toString();
          return WebFileBridge::span(b.argument);
        case XP_WEB_STATUS_DEVICE: {
#if FREEINK_DEVICE_X4 || FREEINK_DEVICE_X3
          const char* device = gpio.deviceIsX3() ? "X3" : "X4";
#else
          const char* device = BoardConfig::ACTIVE.name;
#endif
          return {reinterpret_cast<const uint8_t*>(device), strlen(device)};
        }
      }
      return {nullptr, 0};
    },
    .number = [](void*, XpWebStatusNumber field) -> int32_t {
      switch (field) {
        case XP_WEB_STATUS_API:
          return firmwareidentity::PLUGIN_API_VERSION;
        case XP_WEB_STATUS_RSSI:
          return WiFi.RSSI();
        case XP_WEB_STATUS_HEAP:
          return ESP.getFreeHeap();
        case XP_WEB_STATUS_EMBEDDED_FONTS:
          return CROSSPOINT_VECTOR_FONTS != 0;
        case XP_WEB_STATUS_TIME:
          return millis();
      }
      return 0;
    },
    .hash = [](void*, XpWebText plugin, uint8_t* hash) -> bool {
      uint8_t secret[32];
      if (!deviceSecret(secret)) return false;
      uint8_t input[96];
      memcpy(input, secret, sizeof(secret));
      memcpy(input + sizeof(secret), plugin.data, plugin.len);
      return wc_Sha256Hash(input, sizeof(secret) + plugin.len, hash) == 0;
    },
    .serial = [](void*, uint8_t* bytes) -> bool {
#if !CONFIG_IDF_TARGET_ESP32
      return esp_efuse_read_field_blob(ESP_EFUSE_USER_DATA, bytes, 256) == ESP_OK;
#else
      return false;
#endif
    },
    .send =
        [](void* ctx, uint16_t status, XpWebText body) {
          self(ctx).owner.server->send(status, "application/json", WebFileBridge::string(body));
        }};
void CrossPointWebServer::handleStatus() const {
  WebStatusBridge bridge(*this);
  xp_web_status(&bridge, &WebStatusBridge::services, apMode);
}

void CrossPointWebServer::handleFileList() const { WebFileBridge::page(*this, XP_WEB_PAGE_FILES); }

void CrossPointWebServer::handleFileListData() const { WebFileBridge::route(*this, XP_WEB_LIST); }

void CrossPointWebServer::handleDownload() const { WebFileBridge::route(*this, XP_WEB_DOWNLOAD); }

const XpWebTransfers WebFileBridge::transfers = {
    .files = &WebFileBridge::services,
    .get = [](void* ctx, uint32_t field) -> XpWebText {
      auto& b = self(ctx);
      if (field == XP_WEB_FONT_FAMILY) return span(b.fontState->familyName);
      if (field == XP_WEB_FONT_PATH) return span(b.fontState->filePath);
      if (field == XP_WEB_PLUGIN_PATH) return span(b.pluginState->path);
      if (field == XP_WEB_PLUGIN_TMP) return span(b.pluginState->tmp);
      return span(b.text(field));
    },
    .set =
        [](void* ctx, uint32_t field, XpWebText value) {
          auto& b = self(ctx);
          if (field == XP_WEB_FONT_FAMILY || field == XP_WEB_FONT_PATH) {
            auto& target = field == XP_WEB_FONT_FAMILY ? b.fontState->familyName : b.fontState->filePath;
            target.assign(value.len ? reinterpret_cast<const char*>(value.data) : "", value.len);
          } else if (field == XP_WEB_PLUGIN_PATH || field == XP_WEB_PLUGIN_TMP) {
            auto& target = field == XP_WEB_PLUGIN_PATH ? b.pluginState->path : b.pluginState->tmp;
            target.assign(value.len ? reinterpret_cast<const char*>(value.data) : "", value.len);
          } else
            b.text(field) = string(value);
        },
    .joined_path = [](void* ctx, bool ws) -> XpWebText {
      auto& b = self(ctx);
      const auto& parent = ws ? wsUploadPath : b.uploadState->path;
      const auto& name = ws ? wsUploadFileName : b.uploadState->fileName;
      if (!b.argument.reserve(parent.length() + name.length() + 2)) return {nullptr, 0};
      b.argument = parent;
      if (!b.argument.endsWith("/")) b.argument += "/";
      b.argument += name;
      return span(b.argument);
    },
    .time = [](void*) -> uint32_t { return millis(); },
    .cancel = [](void* ctx) { return self(ctx).owner.dropUploadIfCancelled(); },
    .diagnostic =
        [](void*, uint32_t event, XpWebText x, XpWebText y, size_t a, size_t b, size_t c) {
          const char* first = x.data ? reinterpret_cast<const char*>(x.data) : "";
          const char* second = reinterpret_cast<const char*>(y.data);
          const float kbps = b > 0 ? (a / 1024.0) / (b / 1000.0) : 0;
          switch (static_cast<XpWebTransferDiagnostic>(event)) {
            case XP_WEB_UPLOAD_STOPPED:
              LOG_DBG("WEB", "[UPLOAD] ERROR: handleUpload called but server not running!");
              break;
            case XP_WEB_UPLOAD_UNSAFE:
              LOG_DBG("WEB", "[UPLOAD] Rejected unsafe filename: %.*s", int(x.len), first);
              break;
            case XP_WEB_UPLOAD_START:
              LOG_DBG("WEB", "[UPLOAD] START: %.*s to path: %.*s", int(x.len), first, int(y.len), second);
              break;
            case XP_WEB_UPLOAD_HEAP:
              LOG_DBG("WEB", "[UPLOAD] Free heap: %d bytes", ESP.getFreeHeap());
              break;
            case XP_WEB_UPLOAD_COLLISION:
              LOG_DBG("WEB", "[UPLOAD] Collision: %.*s", int(x.len), first);
              break;
            case XP_WEB_UPLOAD_OOM:
              LOG_ERR("WEB", "OOM: upload buffer");
              break;
            case XP_WEB_UPLOAD_CREATE_FAILED:
              LOG_DBG("WEB", "[UPLOAD] FAILED to create file: %.*s", int(x.len), first);
              break;
            case XP_WEB_UPLOAD_CREATED:
              LOG_DBG("WEB", "[UPLOAD] File created successfully: %.*s", int(x.len), first);
              break;
            case XP_WEB_UPLOAD_FLUSH_FAILED:
              LOG_DBG("WEB", "[UPLOAD] Buffer flush failed: expected %d, wrote %d", a, b);
              break;
            case XP_WEB_UPLOAD_PROGRESS:
              LOG_DBG("WEB", "[UPLOAD] %d bytes (%.1f KB), %.1f KB/s, %d writes", a, a / 1024.0, kbps, c);
              break;
            case XP_WEB_UPLOAD_COMPLETE:
              LOG_DBG("WEB", "[UPLOAD] Complete: %.*s (%d bytes in %lu ms, avg %.1f KB/s)", int(x.len), first, a,
                      static_cast<unsigned long>(b), kbps);
              break;
            case XP_WEB_UPLOAD_DIAGNOSTICS: {
              const float percent = c > 0 ? b * 100.0 / c : 0;
              LOG_DBG("WEB", "[UPLOAD] Diagnostics: %d writes, total write time: %lu ms (%.1f%%)", a,
                      static_cast<unsigned long>(b), percent);
              break;
            }
            case XP_WEB_UPLOAD_ABORTED:
              LOG_DBG("WEB", "Upload aborted");
              break;
            case XP_WEB_WS_DISCONNECT:
              LOG_DBG("WS", "Client %u disconnected", unsigned(a));
              break;
            case XP_WEB_WS_CONNECT:
              LOG_DBG("WS", "Client %u connected", unsigned(a));
              break;
            case XP_WEB_WS_TEXT:
              LOG_DBG("WS", "Text from client %u: %.*s", unsigned(a), int(x.len), first);
              break;
            case XP_WEB_WS_UNSAFE:
              LOG_DBG("WS", "START rejected: invalid filename '%.*s'", int(x.len), first);
              break;
            case XP_WEB_WS_BAD_SIZE:
              LOG_DBG("WS", "START rejected: invalid size token '%.*s'", int(x.len), first);
              break;
            case XP_WEB_WS_COLLISION:
              LOG_DBG("WS", "Upload collision: %.*s", int(x.len), first);
              break;
            case XP_WEB_WS_START:
              LOG_DBG("WS", "Starting upload: %.*s (%d bytes) to %.*s", int(x.len), first, a, int(y.len), second);
              break;
            case XP_WEB_WS_EMPTY:
              LOG_DBG("WS", "Zero-byte upload complete: %.*s", int(x.len), first);
              break;
            case XP_WEB_WS_COMPLETE:
              LOG_DBG("WS", "Upload complete: %.*s (%d bytes in %lu ms, %.1f KB/s)", int(x.len), first, a,
                      static_cast<unsigned long>(b), kbps);
              break;
            case XP_WEB_WS_REMOVED:
              LOG_DBG(y.len == 3 ? "WEB" : "WS", "Deleted incomplete upload: %.*s", int(x.len), first);
              break;
            case XP_WEB_WS_REMOVE_FAILED:
              LOG_DBG(y.len == 3 ? "WEB" : "WS", "Failed to delete incomplete upload: %.*s", int(x.len), first);
              break;
          }
        },
    .ws_send =
        [](void* ctx, uint8_t client, XpWebText value) {
          wsSending = true;
          wsSendDisconnected = false;
          self(ctx).owner.wsServer->sendTXT(client, value.len ? value.data : reinterpret_cast<const uint8_t*>(""),
                                            value.len);
          wsSending = false;
          return wsSendDisconnected;
        },
    .ws_memory_error =
        [](void* ctx, uint8_t client) {
          auto& b = self(ctx);
          const char* message = tr(STR_MEMORY_ERROR);
          if (!b.argument.reserve(strlen(message) + 6)) {
            return transfers.ws_send(ctx, client, {reinterpret_cast<const uint8_t*>("ERROR:"), 6});
          }
          b.argument = "ERROR:";
          b.argument += message;
          return transfers.ws_send(ctx, client, span(b.argument));
        }};

void WebFileBridge::http(const CrossPointWebServer& owner, CrossPointWebServer::UploadState& state, uint32_t event) {
  WebFileBridge bridge(owner);
  bridge.borrowed = &state.file;
  bridge.uploadState = &state;
  XpWebText name{nullptr, 0};
  const uint8_t* bytes = nullptr;
  size_t length = 0;
  if (event != 4 && owner.running && owner.server) {
    const auto& part = owner.server->upload();
    name = span(part.filename);
    bytes = part.buf;
    length = part.currentSize;
  }
  xp_web_upload(&bridge, &transfers, &state.policy, event, name, bytes, length);
  if (!state.file) state.stagedPath = static_cast<const char*>(nullptr);
}

void WebFileBridge::ws(const CrossPointWebServer& owner, uint8_t client, uint32_t event, uint8_t* payload,
                       size_t length) {
  WebFileBridge bridge(owner);
  bridge.borrowed = &wsUploadFile;
  bridge.websocket = true;
  xp_web_ws(&bridge, &transfers, &wsPolicy, client, event, payload, length);
}

void CrossPointWebServer::handleUpload(UploadState& state) const {
  const uint32_t event = running && server ? static_cast<uint32_t>(server->upload().status) : 0;
  WebFileBridge::http(*this, state, event);
  if ((event == UPLOAD_FILE_END && !state.policy.success) || event == UPLOAD_FILE_ABORTED) state.requestFailed = true;
}

void CrossPointWebServer::handleUploadPost(UploadState& state) const {
  if (state.requestFailed && state.policy.success) {
    server->send(400, "text/plain", "An earlier file in this upload failed");
  } else {
    WebFileBridge::http(*this, state, 4);
  }
  state.policy.success = false;
  state.error = "";
}

void CrossPointWebServer::handleCreateFolder() const { WebFileBridge::route(*this, XP_WEB_MKDIR_ROUTE); }

void CrossPointWebServer::handleRename() const { WebFileBridge::route(*this, XP_WEB_RENAME); }

void CrossPointWebServer::handleMove() const { WebFileBridge::route(*this, XP_WEB_MOVE); }

void CrossPointWebServer::handleDelete() const { WebFileBridge::route(*this, XP_WEB_DELETE); }

struct WebConfigBridge : WebFileBridge {
  explicit WebConfigBridge(const CrossPointWebServer& owner) : WebFileBridge(owner) {}
  std::vector<DictionaryEntry> dictionaries;
  std::vector<SettingInfo> settings;
  std::string scratch;
  static WebConfigBridge& config(void* ctx) { return static_cast<WebConfigBridge&>(self(ctx)); }
  static XpWebText view(const std::string& value) {
    return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
  }
  static XpWebText view(const char* value) {
    return {reinterpret_cast<const uint8_t*>(value), value ? strlen(value) : 0};
  }
  static std::string copy(XpWebText value) {
    return std::string(value.len ? reinterpret_cast<const char*>(value.data) : "", value.len);
  }
  static void route(const CrossPointWebServer& owner, XpWebConfigRoute route) {
    WebConfigBridge bridge(owner);
    xp_web_config(static_cast<WebFileBridge*>(&bridge), &services, route);
  }
  static const XpWebConfig services;
};

const XpWebConfig WebConfigBridge::services = {
    .files = &WebFileBridge::services,
    .count = [](void* ctx, uint32_t route
#ifdef XP_SD_FONT_CATALOG
                ,
                XpWebFontChoicesStage stage, XpSdChoices* choices
#endif
                ) -> size_t {
#ifdef XP_SD_FONT_CATALOG
      if (stage == XP_WEB_FONT_CHOICES_BORROW) {
        choices->owner = sdFontSystem.registry().raw();
        choices->family = reinterpret_cast<const uint8_t*>(SETTINGS.sdFontFamilyName);
        choices->length = strlen(SETTINGS.sdFontFamilyName);
        return 0;
      }
#endif
      auto& b = config(ctx);
      switch (static_cast<XpWebConfigRoute>(route)) {
        case XP_WEB_SETTINGS_GET:
        case XP_WEB_SETTINGS_POST:
          DictionaryRegistry::discover(b.dictionaries);
          b.settings = getSettingsList(&sdFontSystem.registry(), &b.dictionaries
#ifdef XP_SD_FONT_CATALOG
                                       ,
                                       choices
#endif
          );
          return b.settings.size();
        case XP_WEB_OPDS_GET:
        case XP_WEB_OPDS_POST:
        case XP_WEB_OPDS_DELETE:
          return OPDS_STORE.getCount();
        case XP_WEB_WIFI_GET:
        case XP_WEB_WIFI_POST:
        case XP_WEB_WIFI_DELETE:
        case XP_WEB_SETTINGS_PAGE:
          return 0;
      }
      return 0;
    },
    .setting =
        [](void* ctx, size_t index, bool readValue, XpWebSetting* out) {
          auto& b = config(ctx);
          const auto& s = b.settings[index];
          *out = {};
          out->key = view(s.key);
          out->hidden = s.webHidden;
          out->name = view(I18N.get(s.nameId));
          if (s.category != StrId::STR_NONE_OPT) out->category = view(I18N.get(s.category));
          out->obfuscated = s.obfuscated;
          switch (s.type) {
            case SettingType::TOGGLE:
              out->kind = XP_WEB_TOGGLE;
              break;
            case SettingType::ENUM:
              out->kind = XP_WEB_ENUM;
              break;
            case SettingType::VALUE:
              out->kind = XP_WEB_VALUE;
              break;
            case SettingType::STRING:
              out->kind = XP_WEB_STRING;
              if (!s.stringSetter) out->string_capacity = s.stringMaxLen;
              break;
            default:
              out->kind = XP_WEB_ACTION;
              break;
          }
          if (s.type == SettingType::ENUM) {
            const auto labels = s.enumLabels();
            out->options = s.enumStringValues.empty() ? labels.size() : s.enumStringValues.size();
            out->off_on = s.enumStringValues.empty() && labels.size() == 2 && labels[0] == StrId::STR_STATE_OFF &&
                          labels[1] == StrId::STR_STATE_ON;
          }
          out->min = s.valueRange.min;
          out->max = s.valueRange.max;
          out->step = s.valueRange.step;
          if (!readValue) return;
          if (s.type == SettingType::STRING) {
            if (s.stringGetter) {
              b.scratch = s.stringGetter();
              out->text = view(b.scratch);
              out->has_value = true;
            } else if (s.stringMaxLen > 0) {
              out->text = view(reinterpret_cast<const char*>(&SETTINGS) + s.stringOffset);
              out->has_value = true;
            }
          } else if (s.valuePtr) {
            out->value = SETTINGS.*(s.valuePtr);
            out->has_value = true;
          } else if (s.type == SettingType::ENUM && s.valueGetter) {
            out->value = s.valueGetter();
            out->has_value = true;
          }
        },
    .option =
        [](void* ctx, size_t index, size_t option) {
          const auto& s = config(ctx).settings[index];
          return s.enumStringValues.empty() ? view(I18N.get(s.enumLabels()[option])) : view(s.enumStringValues[option]);
        },
    .set_setting =
        [](void* ctx, size_t index, int32_t value, XpWebText text) {
          const auto& b = config(ctx);
          const auto& s = b.settings[index];
          if (s.type == SettingType::STRING) {
            const std::string str = copy(text);
            if (s.stringSetter)
              s.stringSetter(str);
            else if (s.stringMaxLen > 0) {
              char* ptr = reinterpret_cast<char*>(&SETTINGS) + s.stringOffset;
              strncpy(ptr, str.c_str(), s.stringMaxLen - 1);
              ptr[s.stringMaxLen - 1] = '\0';
            }
          } else if (s.valuePtr)
            SETTINGS.*(s.valuePtr) = static_cast<uint8_t>(value);
          else if (s.type == SettingType::ENUM && s.valueSetter)
            s.valueSetter(static_cast<uint8_t>(value));
        },
    .save_settings = [](void*) { SETTINGS.saveToFile(); },
    .opds =
        [](void*, size_t index, XpWebOpds* out) {
          const auto* s = OPDS_STORE.getServer(index);
          if (!s) return false;
          *out = {view(s->name), view(s->url), view(s->username), view(s->password), {}};
          for (size_t i = 0; i < OpdsServer::MAX_CUSTOM_HEADERS; ++i)
            out->headers[i] = {view(s->customHeaders[i].name), view(s->customHeaders[i].value)};
          return true;
        },
    .put_opds =
        [](void*, int32_t index, const XpWebOpds* value) {
          OpdsServer s;
          s.name = copy(value->name);
          s.url = copy(value->url);
          s.username = copy(value->username);
          s.password = copy(value->password);
          for (size_t i = 0; i < OpdsServer::MAX_CUSTOM_HEADERS; ++i) {
            s.customHeaders[i].name = copy(value->headers[i].name);
            s.customHeaders[i].value = copy(value->headers[i].value);
          }
          if (index < 0) return OPDS_STORE.addServer(s);
          OPDS_STORE.updateServer(static_cast<size_t>(index), s);
          return true;
        },
    .remove_opds = [](void*, size_t index) { OPDS_STORE.removeServer(index); },
    .page = {requestHeader,
             sendAsset,
             {reinterpret_cast<const uint8_t*>(SettingsPageHtml), sizeof(SettingsPageHtml)},
             {reinterpret_cast<const uint8_t*>(SettingsPageHtmlETag),
              std::char_traits<char>::length(SettingsPageHtmlETag)},
             "text/html"},
    .diagnostic =
        [](void*, uint32_t event, size_t count, XpWebText text) {
          const char* value = text.len ? reinterpret_cast<const char*>(text.data) : "";
          switch (static_cast<XpWebConfigDiagnostic>(event)) {
            case XP_WEB_CONFIG_PAGE:
              LOG_DBG("WEB", "Served settings page");
              break;
            case XP_WEB_CONFIG_SETTINGS:
              LOG_DBG("WEB", "Served settings API");
              break;
            case XP_WEB_CONFIG_SKIPPED:
              LOG_DBG("WEB", "Skipping oversized setting JSON for: %.*s", int(text.len), value);
              break;
            case XP_WEB_CONFIG_APPLIED:
              LOG_DBG("WEB", "Applied %d setting(s)", int(count));
              break;
            case XP_WEB_CONFIG_OPDS_LIST:
              LOG_DBG("WEB", "Served OPDS servers API (%zu servers)", count);
              break;
            case XP_WEB_CONFIG_OPDS_UPDATED:
              LOG_DBG("WEB", "Updated OPDS server at index %d", int(count));
              break;
            case XP_WEB_CONFIG_OPDS_ADDED:
              LOG_DBG("WEB", "Added new OPDS server: %.*s", int(text.len), value);
              break;
            case XP_WEB_CONFIG_OPDS_DELETED:
              LOG_DBG("WEB", "Deleted OPDS server at index %d", int(count));
              break;
            case XP_WEB_CONFIG_WIFI_LIST:
              LOG_DBG("WEB", "Served Wi-Fi credentials API (%zu network(s))", count);
              break;
            case XP_WEB_CONFIG_WIFI_UPDATED:
              LOG_DBG("WEB", "Updated Wi-Fi network at index %d (SSID: %.*s)", int(count), int(text.len), value);
              break;
            case XP_WEB_CONFIG_WIFI_ADDED:
              LOG_DBG("WEB", "Added Wi-Fi network: %.*s", int(text.len), value);
              break;
            case XP_WEB_CONFIG_WIFI_DELETED:
              LOG_DBG("WEB", "Deleted Wi-Fi network at index %d (SSID: %.*s)", int(count), int(text.len), value);
              break;
          }
        }};
static_assert(OpdsServer::MAX_CUSTOM_HEADERS == 2);

void CrossPointWebServer::handleSettingsPage() const { WebConfigBridge::route(*this, XP_WEB_SETTINGS_PAGE); }

void CrossPointWebServer::handleGetSettings() const { WebConfigBridge::route(*this, XP_WEB_SETTINGS_GET); }

void CrossPointWebServer::handlePostSettings() { WebConfigBridge::route(*this, XP_WEB_SETTINGS_POST); }

void CrossPointWebServer::handleGetOpdsServers() const { WebConfigBridge::route(*this, XP_WEB_OPDS_GET); }

void CrossPointWebServer::handlePostOpdsServer() { WebConfigBridge::route(*this, XP_WEB_OPDS_POST); }

void CrossPointWebServer::handleDeleteOpdsServer() { WebConfigBridge::route(*this, XP_WEB_OPDS_DELETE); }

void CrossPointWebServer::handleGetWifiNetworks() const { WebConfigBridge::route(*this, XP_WEB_WIFI_GET); }

void CrossPointWebServer::handlePostWifiNetwork() { WebConfigBridge::route(*this, XP_WEB_WIFI_POST); }

void CrossPointWebServer::handleDeleteWifiNetwork() { WebConfigBridge::route(*this, XP_WEB_WIFI_DELETE); }

// ---------------------------------------------------------------------------
// Browser-side plugins (JS on the SD card)
// ---------------------------------------------------------------------------

struct WebPluginBridge : WebFileBridge {
  explicit WebPluginBridge(const CrossPointWebServer& owner) : WebFileBridge(owner) {}
  std::vector<PluginLocations::Entry> entries;
  std::string scratch;
  static WebPluginBridge& plugins(void* ctx) { return static_cast<WebPluginBridge&>(self(ctx)); }
  static void route(const CrossPointWebServer& owner, XpWebPluginRoute route) {
    WebPluginBridge bridge(owner);
    xp_web_plugins(static_cast<WebFileBridge*>(&bridge), &services, route);
  }
  static void upload(CrossPointWebServer& owner, uint32_t event) {
    WebFileBridge bridge(owner);
    auto& s = owner.pluginFsUpload;
    bridge.pluginState = &s;
    bridge.borrowed = &s.file;

    if (event != UPLOAD_FILE_WRITE) {
      xp_web_plugin_upload(&bridge, &services, &s.policy, event, nullptr, 0);
    } else {
      const auto& part = owner.server->upload();
      xp_web_plugin_upload(&bridge, &services, &s.policy, event, part.buf, part.currentSize);
    }
  }
  static const XpWebPlugins services;
};

const XpWebPlugins WebPluginBridge::services = {
    .transfers = &WebFileBridge::transfers,
    .scan = [](void* ctx) -> size_t {
      auto& b = plugins(ctx);
      b.entries = PluginLocations::scanPlugins();
      return b.entries.size();
    },
    .entry =
        [](void* ctx, size_t index, XpWebPluginEntry* out) {
          const auto& entry = plugins(ctx).entries[index];
          *out = {span(entry.name), span(entry.dir), entry.hasPluginJs, entry.hasManifest, entry.hasDevice};
        },
    .find = [](void* ctx, const char* name) -> XpWebText {
      auto& b = plugins(ctx);
      b.scratch = PluginLocations::findPluginDir(name);
      return span(b.scratch);
    },
    .read = [](void* ctx, const char* path) -> XpWebText {
      auto& b = plugins(ctx);
      if (!path) {
        std::string{}.swap(b.scratch);
        return {nullptr, 0};
      }
      const size_t maxBytes = std::string_view(path).ends_with("/manifest.json") ? 64 * 1024 : 8192;
      if (!Storage.readFileToString("WEB", path, maxBytes, b.scratch)) return {nullptr, 0};
      return span(b.scratch);
    },
    .decode = [](XpWebText text, uint8_t* out, size_t capacity) -> int32_t {
      return freeink::content::base64Decode(reinterpret_cast<const char*>(text.data), text.len, out, capacity);
    },
    .store = [](const char* path, const uint8_t* key, size_t len,
                int64_t expires) { return bookkey::write(path, key, len, expires); },
    .page = {requestHeader,
             sendAsset,
             {reinterpret_cast<const uint8_t*>(RunnerPageHtml), sizeof(RunnerPageHtml)},
             {reinterpret_cast<const uint8_t*>(RunnerPageHtmlETag), std::char_traits<char>::length(RunnerPageHtmlETag)},
             "text/html"},
    .diagnostic =
        [](void*, uint32_t event, XpWebText a, XpWebText b) {
          switch (static_cast<XpWebPluginDiagnostic>(event)) {
            case XP_WEB_PLUGIN_REJECTED:
              LOG_ERR("WEB", "Rejected plugin file write: plugin='%.*s' path='%.*s'", int(a.len),
                      reinterpret_cast<const char*>(a.data), int(b.len), reinterpret_cast<const char*>(b.data));
              break;
            case XP_WEB_PLUGIN_SERVED:
              LOG_DBG("WEB", "Served plugin runner page");
              break;
            case XP_WEB_PLUGIN_JSON_OOM:
              LOG_ERR("WEB", "OOM: JSON response");
              break;
          }
        },
    .file_tag = [](void* ctx, char* etag) -> int32_t {
      auto& b = plugins(ctx);
      auto& file = b.files[0];
      MD5Builder digest;
      digest.begin();
      uint8_t chunk[128];
      int n;
      while ((n = file.read(chunk, sizeof(chunk))) > 0) {
        digest.add(chunk, n);
        resetTaskWatchdogIfSubscribed();
      }
      if (n < 0 || !file.seek(0)) return -1;
      digest.calculate();
      etag[0] = '"';
      digest.getChars(etag + 1);
      etag[33] = '"';
      etag[34] = 0;
      return static_cast<CrossPointHttpServer*>(b.owner.server.get())->matchesFileTag(etag);
    },
};

void CrossPointWebServer::handlePluginList() const { WebPluginBridge::route(*this, XP_WEB_PLUGIN_LIST); }
void CrossPointWebServer::handlePluginFile() const { WebPluginBridge::route(*this, XP_WEB_PLUGIN_FILE); }
void CrossPointWebServer::handleBookKey() { WebPluginBridge::route(*this, XP_WEB_PLUGIN_KEY); }
void CrossPointWebServer::handlePluginRunnerPage() const { WebPluginBridge::route(*this, XP_WEB_PLUGIN_PAGE); }
void CrossPointWebServer::handlePluginFs() { WebPluginBridge::upload(*this, 4); }
void CrossPointWebServer::handlePluginFsUpload() { WebPluginBridge::upload(*this, server->upload().status); }

struct WebRpcBridge : WebFileBridge {
  explicit WebRpcBridge(const CrossPointWebServer& owner) : WebFileBridge(owner) {}
  static const XpWebRpc request;
};

const XpWebRpc WebRpcBridge::request = {
    .files = &WebFileBridge::services,
    .send = sendJsonLiteral,
    .release =
        [](void* ctx, bool arguments) {
          auto& b = self(ctx);
          b.argument = static_cast<const char*>(nullptr);
          if (arguments) releaseRequestArguments(b.owner.server.get());
        },
};

struct WebRelayBridge : WebRpcBridge {
  explicit WebRelayBridge(CrossPointWebServer& owner) : WebRpcBridge(owner), mutableOwner(owner) {}
  CrossPointWebServer& mutableOwner;
  std::string url, method, body;
  pluginhttp::Headers headers;
  static WebRelayBridge& relay(void* ctx) { return static_cast<WebRelayBridge&>(self(ctx)); }
  static const XpWebRelay services;
};
const XpWebRelay WebRelayBridge::services = {
    .request = &WebRpcBridge::request,
    .prepare =
        [](void* ctx, XpWebText url, XpWebText method, XpWebText body) {
          auto& b = relay(ctx);
          b.url.assign(reinterpret_cast<const char*>(url.data), url.len);
          b.method.assign(reinterpret_cast<const char*>(method.data), method.len);
          b.body.assign(reinterpret_cast<const char*>(body.data), body.len);
        },
    .suspend =
        [](void* ctx, bool suspend) {
          auto& b = relay(ctx);
          if (suspend) {
            b.mutableOwner.suspendTransferServices();
          } else {
            b.mutableOwner.resumeTransferServices();
          }
        },
    .request_tls =
        [](void* ctx, XpRelaySink* sink, XpRelayPush push) {
          auto& b = relay(ctx);
          auto& server = static_cast<CrossPointHttpServer&>(*b.owner.server);
          bool complete = false, started = false;
          LOG_DBG("WEB", "Relay TLS start: heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
                  (unsigned)ESP.getMaxAllocHeap());
          pluginhttp::requestStream(
              nullptr, b.url, b.method, b.body, b.headers,
              [&](int code, const pluginhttp::Headers& headers, long length) {
                const XpRelayHead head{code, static_cast<int32_t>(length), &headers, headers.size(), server.minor()};
                started = push(sink, &head, {nullptr, 0});
                return started;
              },
              [&](const uint8_t* data, size_t len) { return push(sink, nullptr, {data, len}); }, complete,
              [] {
                resetTaskWatchdogIfSubscribed();
                return false;
              });
          if (started && !complete) server.client().stop();
          return complete;
        },
    .header = [](const void* headers, size_t index) -> XpWebHeader {
      const auto& h = (*static_cast<const pluginhttp::Headers*>(headers))[index];
      return {span(h.first), span(h.second)};
    },
    .request_header =
        [](void* ctx, XpWebHeader header) {
          relay(ctx).headers.emplace_back(WebConfigBridge::copy(header.name), WebConfigBridge::copy(header.value));
        },
    .write =
        [](void* ctx, XpWebText bytes) {
          return static_cast<CrossPointHttpServer&>(*relay(ctx).owner.server).relayWrite(bytes);
        },
};

struct WebCryptoBridge : WebRpcBridge {
  explicit WebCryptoBridge(CrossPointWebServer& owner) : WebRpcBridge(owner) {}
  std::optional<freeink::content::WolfsslCrypto> crypto;
  std::unique_ptr<uint8_t[]> buffers[4];
  std::vector<uint8_t> first, second;
  std::string password;
  String encoded;
  static WebCryptoBridge& crypt(void* ctx) { return static_cast<WebCryptoBridge&>(self(ctx)); }
  static const XpWebCrypto services;
};
const XpWebCrypto WebCryptoBridge::services = {
    .request = &WebRpcBridge::request,
    .initialize = [](void* ctx) { crypt(ctx).crypto.emplace(); },
    .allocate = [](void* ctx, uint32_t slot, size_t n) -> uint8_t* {
      auto& buffer = crypt(ctx).buffers[slot];
      buffer = makeUniqueNoThrow<uint8_t[]>(n);
      return buffer.get();
    },
    .decode = [](XpWebText text, uint8_t* out, size_t capacity) -> int32_t {
      return freeink::content::base64Decode(reinterpret_cast<const char*>(text.data), text.len, out, capacity);
    },
    .call = [](void* ctx, uint32_t operation, XpWebText a, XpWebText b, XpWebText data, uint8_t* out,
               size_t capacity) -> ptrdiff_t {
      auto& bridge = crypt(ctx);
      auto& c = *bridge.crypto;
      switch (static_cast<XpWebCryptoOp>(operation)) {
        case XP_WEB_RANDOM:
          c.randomBytes(out, capacity);
          return 1;
        case XP_WEB_SHA1:
          c.sha1(data.data, data.len, out);
          return 1;
        case XP_WEB_SHA256:
          c.sha256(data.data, data.len, out);
          return 1;
        case XP_WEB_AES_ENCRYPT: {
          auto aes = makeUniqueNoThrow<Aes>();
          if (!out || !aes) return -2;
          return wc_AesSetKey(aes.get(), a.data, 16, b.data, AES_ENCRYPTION) == 0 &&
                         wc_AesCbcEncrypt(aes.get(), out, out, capacity) == 0
                     ? 1
                     : -1;
        }
        case XP_WEB_AES_DECRYPT:
          return c.aes128CbcDecrypt(a.data, b.data, data.data, data.len, out) ? 1 : -1;
        case XP_WEB_RSA_PRIVATE:
          return c.rsaPrivateRaw(a.data, a.len, data.data, data.len, out, capacity);
        case XP_WEB_RSA_GENERATE: {
          freeink::content::RsaKeyPairDer key;
          const bool ok = c.rsaGenerate(&key);
          bridge.first = std::move(key.spki);
          bridge.second = std::move(key.pkcs8);
          return ok ? 1 : -1;
        }
        case XP_WEB_RSA_PUBLIC: {
          size_t size = 0;
          return c.rsaPublicEncrypt(a.data, a.len, data.data, data.len, out, capacity, &size)
                     ? static_cast<ptrdiff_t>(size)
                     : -1;
        }
        case XP_WEB_RSA_SIGN:
          return c.rsaPrivateSignRaw(a.data, a.len, data.data, out) ? 1 : -1;
        case XP_WEB_PKCS12:
          return c.pkcs12Extract(data.data, data.len, bridge.password, &bridge.first, &bridge.second) ? 1 : -1;
      }
      return -1;
    },
    .output = [](void* ctx, uint32_t index) -> XpWebText {
      const auto& bytes = index == 0 ? crypt(ctx).first : crypt(ctx).second;
      return {bytes.data(), bytes.size()};
    },
    .last_error = [](void* ctx) -> XpWebText { return span(crypt(ctx).crypto->lastError); },
    .password = [](void* ctx,
                   XpWebText text) { crypt(ctx).password.assign(reinterpret_cast<const char*>(text.data), text.len); },
    .encode =
        [](void* ctx, XpWebText bytes, XpWebText* output) {
          const uint8_t empty = 0;
          auto& encoded = crypt(ctx).encoded;
          encoded = base64::encode(bytes.len ? bytes.data : &empty, bytes.len);
          *output = span(encoded);
          return !(bytes.len && encoded.isEmpty()) && encoded != "-FAIL-";
        },
    .clear =
        [](void* ctx) {
          auto& b = crypt(ctx);
          for (auto& buffer : b.buffers) buffer.reset();
          std::vector<uint8_t>{}.swap(b.first);
          std::vector<uint8_t>{}.swap(b.second);
          std::string{}.swap(b.password);
          b.encoded = static_cast<const char*>(nullptr);
        },
    .oom = [](void*, const char* operation) { LOG_ERR("WEB", "OOM: crypto %s", operation); },
};

void CrossPointWebServer::handleRelay() {
  WebRelayBridge bridge(*this);
  xp_web_relay(static_cast<WebFileBridge*>(&bridge), &WebRelayBridge::services);
}
void CrossPointWebServer::handleCrypto() {
  WebCryptoBridge bridge(*this);
  xp_web_crypto(static_cast<WebFileBridge*>(&bridge), &WebCryptoBridge::services);
}

// SDK transport, HAL handles and JSON serialization remain synchronous leaves.
struct WebFetchBridge : WebRpcBridge {
  explicit WebFetchBridge(CrossPointWebServer& owner) : WebRpcBridge(owner), mutableOwner(owner) {}
  CrossPointWebServer& mutableOwner;
  std::string url, dest, part;
  pluginhttp::Headers headers;
  std::optional<WifiPowerSaveGuard> powerSave;
  String errorBody;
  template <typename Configure>
  static XpWebFetchResult single(WebFetchBridge& b, const char* method, XpWebText body, const freeink::FetchSink& sink,
                                 const freeink::SecureHttpClient::AbortCallback& poll, const Configure& configure) {
    freeink::SecureHttpClient http;
    if (!http.begin(b.url)) return {-1, 0, false, {nullptr, 0}};
    configure(http, true);
    const int status = http.sendRequest(
        method, body.data, body.len,
        [&](const uint8_t* data, size_t n) {
          if (http.getStatus() >= 200 && http.getStatus() < 300) return sink.write(data, n);
          constexpr size_t limit = 512;
          const auto count = std::min(n, limit - b.errorBody.length());
          if (!b.errorBody.concat(reinterpret_cast<const char*>(data), count)) return false;
          resetTaskWatchdogIfSubscribed();
          return b.errorBody.length() < limit;
        },
        poll);
    return {status, http.hasContentLength() ? http.getContentLength() : 0,
            status >= 200 && status < 300 && http.responseComplete(), span(b.errorBody)};
  }
  static WebFetchBridge& fetch(void* ctx) { return static_cast<WebFetchBridge&>(self(ctx)); }
  static const XpWebFetch services;
};
const XpWebFetch WebFetchBridge::services = {
    .request = &WebRpcBridge::request,
    .prepare =
        [](void* ctx, uint32_t field, XpWebText bytes) {
          auto& b = fetch(ctx);
          auto& out = field == 0 ? b.url : field == 1 ? b.dest : b.part;
          if (field == 2) out = b.dest;
          out.append(reinterpret_cast<const char*>(bytes.data), bytes.len);
        },
    .request_header =
        [](void* ctx, XpWebHeader header) {
          fetch(ctx).headers.emplace_back(WebConfigBridge::copy(header.name), WebConfigBridge::copy(header.value));
        },
    .path = [](void* ctx, uint32_t slot) -> XpWebText {
      const auto& b = fetch(ctx);
      return span(slot == 0 ? b.url : slot == 1 ? b.dest : b.part);
    },
    .directory =
        [](void*, XpWebText path) {
          Storage.ensureDirectoryExists(std::string(reinterpret_cast<const char*>(path.data), path.len).c_str());
        },
    .suspend =
        [](void* ctx, bool suspend) {
          auto& b = fetch(ctx);
          if (suspend) {
            b.mutableOwner.suspendTransferServices();
            b.powerSave.emplace();
          } else {
            b.powerSave.reset();
            b.mutableOwner.resumeTransferServices();
          }
        },
    .run = [](void* ctx, size_t offset, const char* method, XpWebText body, void* sinkCtx,
              const XpWebFetchSink* callbacks) -> XpWebFetchResult {
      auto& b = fetch(ctx);
      freeink::FetchOptions options;
      options.startOffset = offset;
      freeink::FetchSink sink;
      sink.write = [&](const uint8_t* data, size_t len) { return callbacks->write(sinkCtx, {data, len}); };
      sink.rewind = [&] { return callbacks->rewind(sinkCtx); };
      const auto poll = [&] { return callbacks->poll(sinkCtx); };
      const auto configure = [&](freeink::SecureHttpClient& http, bool sameOrigin) {
        callbacks->configure(sinkCtx, &http, sameOrigin);
        if (sameOrigin && !b.headers.empty()) {
          http.connect(poll);
          for (const auto& header : b.headers) http.addHeader(header.first, header.second);
        }
      };
      if (strcmp(method, "GET") != 0 || body.len != 0) return single(b, method, body, sink, poll, configure);
      const auto result = freeink::fetchResumable(b.url, options, configure, sink, poll);
      return {result.status, result.total, result.complete, {nullptr, 0}};
    },
    .configure =
        [](void*, void* client, const char* agent, uint32_t timeout, bool) {
          auto& http = *static_cast<freeink::SecureHttpClient*>(client);
          http.setUserAgent(agent);
          // Preserve the SDK transport's existing trust mode (no CA bundle).
          http.setInsecure();
          http.setTimeout(timeout);
        },
    .time = WebFileBridge::transfers.time,
    .diagnostic =
        [](void* ctx, uint32_t event, size_t bytes, uint32_t elapsed, const char* text, bool connected) {
          const auto& url = fetch(ctx).url;
          switch (static_cast<XpWebFetchDiagnostic>(event)) {
            case XP_WEB_FETCH_PROGRESS:
              LOG_DBG("WEB", "Fetch %u bytes, heap %u", (unsigned)bytes, (unsigned)ESP.getFreeHeap());
              break;
            case XP_WEB_FETCH_FAILED:
              LOG_ERR("WEB", "Fetch failed after %u bytes in %lu ms: %s", (unsigned)bytes, (unsigned long)elapsed,
                      url.c_str());
              break;
            case XP_WEB_FETCH_DONE:
              LOG_INF("WEB", "Fetch %s: %u bytes in %lu ms, browser %s: %s", text, (unsigned)bytes,
                      (unsigned long)elapsed, connected ? "connected" : "disconnected", url.c_str());
              break;
          }
        },

};

void CrossPointWebServer::handleFetch() {
  WebFetchBridge bridge(*this);
  xp_web_fetch(static_cast<WebFileBridge*>(&bridge), &WebFetchBridge::services);
}

struct WebJobBridge : WebFileBridge {
  std::unique_ptr<XpWebJobQueue>& queue;
  static XpWebJobQueue* allocate(void* ctx) {
    auto& jobs = static_cast<WebJobBridge&>(self(ctx)).queue;
    if (!jobs) {
      jobs = makeUniqueNoThrow<XpWebJobQueue>();
      if (jobs) xp_web_job_init(jobs.get());
    }
    return jobs.get();
  }
  static void route(CrossPointWebServer& owner, XpWebJobRoute route) {
    WebJobBridge bridge{WebFileBridge(owner), owner.pluginJobs};
    xp_web_job_route(static_cast<WebFileBridge*>(&bridge), &services, owner.pluginJobs.get(), allocate, route);
  }
  static const XpWebJobServices services;
};

const XpWebJobServices WebJobBridge::services = {
    .files = &WebFileBridge::services,
    .time = WebFileBridge::transfers.time,
    .send = sendJsonLiteral,
    // Queued/expired/stale/completed map to the original WEB milestones.
    .diagnostic = [](void*, uint32_t event, uint32_t id, XpWebText plugin, XpWebText action) {
      switch (static_cast<XpWebJobDiagnostic>(event)) {
        case XP_WEB_JOB_QUEUED:
          LOG_INF("WEB", "Plugin job %u queued: %.*s/%.*s", (unsigned)id, static_cast<int>(plugin.len),
                  reinterpret_cast<const char*>(plugin.data), static_cast<int>(action.len),
                  reinterpret_cast<const char*>(action.data));
          break;
        case XP_WEB_JOB_EXPIRED:
          LOG_INF("WEB", "Plugin job %u lease expired; requeued", (unsigned)id);
          break;
        case XP_WEB_JOB_STALE:
          LOG_INF("WEB", "Plugin job %u: stale completion ignored", (unsigned)id);
          break;
        case XP_WEB_JOB_DONE:
        case XP_WEB_JOB_FAILED:
          LOG_INF("WEB", "Plugin job %u %s", (unsigned)id, event == XP_WEB_JOB_DONE ? "done" : "failed");
          break;
      }
    }};

void CrossPointWebServer::handlePluginJobSubmit() { WebJobBridge::route(*this, XP_WEB_JOB_SUBMIT); }
void CrossPointWebServer::handlePluginJobClaim() { WebJobBridge::route(*this, XP_WEB_JOB_CLAIM); }
void CrossPointWebServer::handlePluginJobComplete() { WebJobBridge::route(*this, XP_WEB_JOB_COMPLETE); }
void CrossPointWebServer::handlePluginJobStatus() { WebJobBridge::route(*this, XP_WEB_JOB_STATUS); }

// WebSocket callback trampoline
void CrossPointWebServer::wsEventCallback(uint8_t num, WStype_t type, uint8_t* payload, size_t length) {
  if (wsInstance) {
    wsInstance->onWebSocketEvent(num, type, payload, length);
  }
}

// WebSocket event handler for fast binary uploads
// Protocol:
//   1. Client sends TEXT message: "START:<filename>:<size>:<path>"
//   2. Client sends BINARY messages with file data chunks
//   3. Server sends TEXT "PROGRESS:<received>:<total>" after each chunk
//   4. Server sends TEXT "DONE" or "ERROR:<message>" when complete
void CrossPointWebServer::onWebSocketEvent(uint8_t num, WStype_t type, uint8_t* payload, size_t length) {
  if (num < WEBSOCKETS_SERVER_CLIENT_MAX) wsLastActivity[num] = type == WStype_DISCONNECTED ? 0 : millis();
  switch (type) {
    case WStype_DISCONNECTED:
      if (wsSending) {
        wsSendDisconnected = true;
        break;
      }
      WebFileBridge::ws(*this, num, 0, payload, length);
      break;
    case WStype_CONNECTED:
      WebFileBridge::ws(*this, num, 1, payload, length);
      break;
    case WStype_TEXT:
      WebFileBridge::ws(*this, num, 2, payload, length);
      break;
    case WStype_BIN:
      WebFileBridge::ws(*this, num, 3, payload, length);
      break;
    default:
      break;
  }
}

// --- Font management handlers ---

struct WebFontBridge : WebFileBridge {
  explicit WebFontBridge(const CrossPointWebServer& owner) : WebFileBridge(owner) {}
#ifndef XP_SD_FONT_CATALOG
  std::vector<uint8_t> sizes;
  char path[SdCardFontFamilyInfo::PATH_BUFFER_SIZE];
#endif
  static WebFontBridge& fonts(void* ctx) { return static_cast<WebFontBridge&>(self(ctx)); }
  static void route(const CrossPointWebServer& owner, XpWebFontRoute route) {
    WebFontBridge bridge(owner);
    xp_web_fonts(static_cast<WebFileBridge*>(&bridge), &services, route);
  }
  static void upload(CrossPointWebServer& owner, uint32_t event) {
    static_assert(CrossPointWebServer::FontUploadState::BUFFER_SIZE == XP_WEB_BUFFER_CAPACITY);
    WebFileBridge bridge(owner);
    auto& s = owner.fontUpload;
    bridge.fontState = &s;
    bridge.borrowed = &s.file;

    if (event == 4) {
      xp_web_font_upload(&bridge, &services, &s.policy, event, {nullptr, 0}, nullptr, 0);
    } else {
      const auto& part = owner.server->upload();
      xp_web_font_upload(&bridge, &services, &s.policy, event, span(part.filename), part.buf, part.currentSize);
    }
  }
  static const XpWebFonts services;
};

const XpWebFonts WebFontBridge::services = {
    .transfers = &WebFileBridge::transfers,
#ifdef XP_SD_FONT_CATALOG
    .registry = [](void*, bool* vectors) -> const XpLoadedFonts* {
      *vectors = HalMemory::getPsramHeap().totalBytes > 0;
      return sdFontSystem.registry().raw();
    },
#else
    .registry = [](void*, uint32_t op) -> size_t {
      switch (static_cast<XpWebFontRegistryOp>(op)) {
        case XP_WEB_FONT_REFRESH:
          sdFontSystem.refreshIfDirty();
          return sdFontSystem.registry().getFamilies().size();
        case XP_WEB_FONT_MAX:
          return SdCardFontRegistry::MAX_SD_FAMILIES;
        case XP_WEB_FONT_PSRAM:
          return HalMemory::getPsramHeap().totalBytes > 0;
        case XP_WEB_FONT_DIRTY:
          sdFontSystem.markRegistryDirty();
          return 0;
      }
      return 0;
    },
    .family =
        [](void* ctx, size_t index, XpWebFontFamily* out) {
          auto& b = fonts(ctx);
          const auto& family = sdFontSystem.registry().getFamilies()[index];
          b.sizes = family.availableSizes();
          *out = {span(family.name), {b.sizes.data(), b.sizes.size()}, family.files.size()};
        },
    .file = [](void* ctx, size_t familyIndex, size_t index) -> XpWebText {
      auto& b = fonts(ctx);
      const auto& family = sdFontSystem.registry().getFamilies()[familyIndex];
      if (!family.filePath(family.files[index], b.path, sizeof(b.path))) return {nullptr, 0};
      return {reinterpret_cast<const uint8_t*>(b.path), strlen(b.path)};
    },
#endif
    .install =
        [](void*, uint32_t op,
#ifdef XP_SD_FONT_CATALOG
           const XpWebFontInstallRequest* request
#else
           const char* family, const char* filename, uint8_t* out, size_t capacity
#endif
        ) {
#ifdef XP_SD_FONT_CATALOG
          const char* family = request->family;
          const char* filename = request->filename;
#endif
          FontInstaller installer(sdFontSystem.registry());
          switch (static_cast<XpWebFontInstallOp>(op)) {
            case XP_WEB_FONT_VALID_FAMILY:
              return FontInstaller::isValidFamilyName(family);
            case XP_WEB_FONT_VALID_CPFONT:
              return FontInstaller::isValidCpfontFilename(filename);
            case XP_WEB_FONT_VALID_VECTOR:
              return FontInstaller::isValidVectorFontFilename(filename);
            case XP_WEB_FONT_ENSURE_DIR:
#ifdef XP_SD_FONT_CATALOG
              return FontInstaller::ensureFamilyDirAt(request->root, family);
#else
              return installer.ensureFamilyDir(family);
#endif
            case XP_WEB_FONT_BUILD_PATH:
#ifdef XP_SD_FONT_CATALOG
              return false;  // Rust formats upload paths before calling storage.
#else
              installer.buildFontPath(family, filename, reinterpret_cast<char*>(out), capacity);
              return true;
#endif
            case XP_WEB_FONT_REMOVE_FAMILY:
              return installer.deleteFamily(family) == FontInstaller::Error::OK;
          }
          return false;
        },
    .page = {requestHeader,
             sendAsset,
             {reinterpret_cast<const uint8_t*>(FontsPageHtml), sizeof(FontsPageHtml)},
             {reinterpret_cast<const uint8_t*>(FontsPageHtmlETag), std::char_traits<char>::length(FontsPageHtmlETag)},
             "text/html"},
    .diagnostic =
        [](void*, uint32_t event, XpWebText a, XpWebText b, size_t bytes, bool valid) {
          const char* x = a.len ? reinterpret_cast<const char*>(a.data) : "";
          const char* y = b.len ? reinterpret_cast<const char*>(b.data) : "";
          switch (static_cast<XpWebFontDiagnostic>(event)) {
            case XP_WEB_FONT_SERVED:
              LOG_DBG("WEB", "Served fonts page");
              break;
            case XP_WEB_FONT_BAD_FAMILY:
              LOG_ERR("WEB", "Invalid font family name: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_BAD_NAME:
              LOG_ERR("WEB", "Invalid font filename: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_DIR_FAILED:
              LOG_ERR("WEB", "Failed to create font family dir");
              break;
            case XP_WEB_FONT_OOM:
              LOG_ERR("WEB", "OOM: font upload buffer");
              break;
            case XP_WEB_FONT_OPEN_FAILED:
              LOG_ERR("WEB", "Failed to open font file for write: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_STARTED:
              LOG_DBG("WEB", "Font upload started: %.*s -> %.*s", int(a.len), x, int(b.len), y);
              break;
            case XP_WEB_FONT_BAD_MAGIC:
              LOG_ERR("WEB", "Invalid font magic bytes");
              break;
            case XP_WEB_FONT_WRITE_FAILED:
              LOG_ERR("WEB", "Font upload write failed: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_ENDED:
              LOG_DBG("WEB", "Font upload end: valid=%d, %zu bytes", valid, bytes);
              break;
            case XP_WEB_FONT_ABORTED:
              LOG_DBG("WEB", "Font upload aborted");
              break;
            case XP_WEB_FONT_COMPLETE:
              LOG_DBG("WEB", "Font upload complete: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_DELETED:
              LOG_DBG("WEB", "Deleted font family: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_DELETE_FAILED:
              LOG_ERR("WEB", "Failed to delete font family: %.*s", int(a.len), x);
              break;
            case XP_WEB_FONT_JSON_OOM:
              LOG_ERR("WEB", "OOM: JSON response");
              break;
          }
        }};

void CrossPointWebServer::handleFontsPage() const { WebFontBridge::route(*this, XP_WEB_FONT_PAGE); }
void CrossPointWebServer::handleFontList() const { WebFontBridge::route(*this, XP_WEB_FONT_LIST); }
void CrossPointWebServer::handleFontDelete() { WebFontBridge::route(*this, XP_WEB_FONT_DELETE); }
void CrossPointWebServer::handleFontUpload() { WebFontBridge::upload(*this, 4); }
void CrossPointWebServer::handleFontUploadData() { WebFontBridge::upload(*this, server->upload().status); }
