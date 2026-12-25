// Synchronous platform operations for the loop task. The HTTP connection,
// routing, framing and request lifetime belong to the Rust session.
#include <BoardConfig.h>
#include <Crypto.h>
#include <HalGPIO.h>
#include <HalMemory.h>
#include <HalStorage.h>
#include <I18n.h>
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
#include <wolfssl/wolfcrypt/aes.h>
#include <wolfssl/wolfcrypt/hash.h>
#include <xp_ui.h>
#include <xp_web_physical.h>
#include <xp_web_storage.h>

#include <algorithm>
#include <array>
#include <cstdlib>
#include <cstring>
#include <optional>
#include <string_view>

#include "CrossPointSettings.h"
#include "FontInstaller.h"
#include "MappedInputManager.h"
#include "SdCardFontSystem.h"
#include "SettingsList.h"
#include "util/DictionaryRegistry.h"
#include "util/FirmwareIdentity.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"
#include "util/TaskWatchdog.h"
extern MappedInputManager mappedInputManager;

namespace {
XpWebText span(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
XpWebText span(const String& value) { return {reinterpret_cast<const uint8_t*>(value.c_str()), value.length()}; }
XpWebText view(const char* value) { return {reinterpret_cast<const uint8_t*>(value), value ? strlen(value) : 0}; }
XpWebText view(const std::string& value) { return span(value); }
std::string copy(XpWebText v) { return {v.len ? reinterpret_cast<const char*>(v.data) : "", v.len}; }

struct Schema {
  DictionaryRegistry::Context registry;
  std::vector<DictionaryEntry> dictionaries;
  std::vector<SettingInfo> settings;
};
Schema& config(void* p) { return *static_cast<Schema*>(p); }
struct Tls {
  std::string url, method, body, dest, part;
  pluginhttp::Headers headers;
  String errorBody;
};
Tls& tls(void* p) { return *static_cast<Tls*>(p); }
template <typename Configure>
static XpWebFetchResult single(Tls& b, const char* method, XpWebText body, const freeink::FetchSink& sink,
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

struct CryptoBuffers {
  std::optional<freeink::content::WolfsslCrypto> crypto;
  std::unique_ptr<uint8_t[]> buffers[4];
  std::vector<uint8_t> first, second;
  std::string password;
  String encoded;
};
CryptoBuffers& cryptBuffers(void* p) { return *static_cast<CryptoBuffers*>(p); }
struct PluginScanStorage {
  using Entries = std::vector<PluginLocations::Entry>;
  uintptr_t storage[96];
  bool ready = false;
  std::string scratch;
  Entries& entries() { return *std::launder(reinterpret_cast<Entries*>(storage)); }
  ~PluginScanStorage() {
    if (ready) entries().~Entries();
  }
};
PluginScanStorage& plugins(void* p) { return *static_cast<PluginScanStorage*>(p); }
}  // namespace
extern "C" {
uint32_t xp_web_ticks() { return millis(); }
void xp_web_yield() { yield(); }
void xp_web_watchdog() { resetTaskWatchdogIfSubscribed(); }
bool xp_web_show_hidden() { return SETTINGS.showHiddenFiles; }
bool xp_web_plugins_enabled() { return SETTINGS.pluginsEnabled; }

void xp_web_sha1(XpWebText key, XpWebText guid, uint8_t* out) {
  uint8_t input[60];
  if (key.len != 24 || guid.len != 36) return;
  memcpy(input, key.data, 24);
  memcpy(input + 24, guid.data, 36);
  wc_ShaHash(input, sizeof(input), out);
}
const char* xp_web_hostname() { return WiFi.getHostname(); }
size_t xp_web_ip(bool ap, uint8_t* output) {
  const auto ip = ap ? WiFi.softAPIP() : WiFi.localIP();
  return snprintf(reinterpret_cast<char*>(output), 16, "%u.%u.%u.%u", ip[0], ip[1], ip[2], ip[3]);
}
uint32_t xp_web_radio_mode() { return WiFi.getMode(); }
bool xp_web_station_connected() { return WiFi.status() == WL_CONNECTED; }
void xp_web_wifi_awake() {
  WiFi.setSleep(false);
  WiFi.setAutoReconnect(true);
}
void xp_web_delay(uint32_t ms) { delay(ms); }
void xp_web_transport_error(bool memory) {
  if (memory) {
    LOG_ERR("WEB", "Out of memory");
  } else {
    LOG_DBG("WEB", "Client disconnected");
  }
}
bool xp_web_sample_back(XpUiInput* input, uint8_t homeAction) {
  const auto home = static_cast<HomeButtonAction>(homeAction);
  if (mappedInputManager.isPressed(MappedInputManager::Button::Back)) input->held = XP_UI_BACK;
  if (mappedInputManager.wasPressed(MappedInputManager::Button::Back, home)) input->pressed = XP_UI_BACK;
  return mappedInputManager.wasHomeGesture(home);
}
XpWebText xp_web_version() { return view(CROSSPOINT_VERSION); }
XpWebText xp_web_family() { return view(firmwareidentity::FAMILY); }
XpWebText xp_web_capabilities() { return view(firmwareidentity::PLUGIN_CAPABILITIES); }
XpWebText xp_web_board() {
#if FREEINK_DEVICE_X4 || FREEINK_DEVICE_X3
  return view(gpio.deviceIsX3() ? "X3" : "X4");
#else
  return view(BoardConfig::ACTIVE.name);
#endif
}
int32_t xp_web_api() { return firmwareidentity::PLUGIN_API_VERSION; }
int32_t xp_web_rssi() { return WiFi.RSSI(); }
int32_t xp_web_heap() { return ESP.getFreeHeap(); }
bool xp_web_vectors() { return CROSSPOINT_VECTOR_FONTS != 0; }
bool xp_web_sha256(XpWebText input, uint8_t* out) { return wc_Sha256Hash(input.data, input.len, out) == 0; }
const XpLoadedFonts* xp_web_font_registry(void*, bool* vectors) {
  *vectors = HalMemory::getPsramHeap().totalBytes > 0;
  return sdFontSystem.registry().raw();
}
bool xp_web_family_valid(const char* family) { return FontInstaller::isValidFamilyName(family); }
bool xp_web_cpfont_valid(const char* name) { return FontInstaller::isValidCpfontFilename(name); }
bool xp_web_vector_valid(const char* name) { return FontInstaller::isValidVectorFontFilename(name); }
bool xp_web_family_create(const char* root, const char* family) {
  return FontInstaller::ensureFamilyDirAt(root, family);
}
bool xp_web_family_remove(const char* family, bool* save) {
  *save = false;
  if (!FontInstaller::isValidFamilyName(family)) return false;
  bool found = false;
  for (const auto* root : {FontInstallCatalog::FONTS_DIR_HIDDEN, FontInstallCatalog::FONTS_DIR_VISIBLE}) {
    char dir[160];
    snprintf(dir, sizeof(dir), "%s/%s", root, family);
    if (!Storage.exists(dir)) continue;
    if (!Storage.removeDir(dir)) {
      LOG_ERR("FONT", "Failed to remove family dir: %s", dir);
      return false;
    }
    found = true;
  }
  if (found && strcmp(SETTINGS.sdFontFamilyName, family) == 0) {
    SETTINGS.sdFontFamilyName[0] = 0;
    SETTINGS.fontPointSize = snapToNearestPointSize(BUILTIN_READER_POINT_SIZES, std::size(BUILTIN_READER_POINT_SIZES),
                                                    SETTINGS.fontPointSize);
    *save = true;
  }
  return true;
}
void* xp_web_plugins_new() { return new (std::nothrow) PluginScanStorage; }
void xp_web_plugins_delete(void* p) { delete static_cast<PluginScanStorage*>(p); }
void xp_web_scan_begin(void* p, const char* const* roots, XpPluginLocationOps* ops) {
  PluginLocations::beginScan(plugins(p).storage, roots, ops);
}
size_t xp_web_scan_finish(void* p) {
  auto& b = plugins(p);
  const size_t count = PluginLocations::finishScan(b.storage);
  b.ready = true;
  return count;
}
bool xp_web_scan_sample(void* p, size_t i, XpWebPluginEntry* out) {
  auto& b = plugins(p);
  const auto& entry = b.entries()[i];
  *out = {span(entry.name), span(entry.dir), entry.hasPluginJs, entry.hasManifest, entry.hasDevice};
  return PluginLocations::isPluginQuarantined(entry.dir);
}
void xp_web_scan_keep(void* p, size_t to, size_t from) { PluginLocations::keepPlugin(plugins(p).storage, to, from); }
XpWebText xp_web_manifest(void* p, const char* path, size_t limit) {
  auto& scratch = plugins(p).scratch;
  if (!path) {
    std::string{}.swap(scratch);
    return {nullptr, 0};
  }
  if (!Storage.readBoundedFile("WEB", path, limit, scratch)) return {nullptr, 0};
  return span(scratch);
}
bool xp_web_file_digest(XpSdFileSlot* slot, char* etag) {
  auto& file = *std::launder(reinterpret_cast<HalFile*>(slot));
  MD5Builder digest;
  digest.begin();
  uint8_t chunk[128];
  int n;
  while ((n = file.read(chunk, sizeof(chunk))) > 0) {
    digest.add(chunk, n);
    resetTaskWatchdogIfSubscribed();
  }
  if (n < 0 || !file.seek(0)) return false;
  digest.calculate();
  etag[0] = '"';
  digest.getChars(etag + 1);
  etag[33] = '"';
  etag[34] = 0;

  return true;
}
void* xp_web_schema_new(XpDictionaryRegistry* io) {
  auto* b = new (std::nothrow) Schema;
  if (b) {
    b->dictionaries.reserve(8);
    b->registry.output = &b->dictionaries;
    *io = DictionaryRegistry::services(b->registry);
  }
  return b;
}
void xp_web_schema_delete(void* p) { delete static_cast<Schema*>(p); }
void xp_web_choices(XpSdChoices* choices) {
  choices->owner = sdFontSystem.registry().raw();
  choices->family = reinterpret_cast<const uint8_t*>(SETTINGS.sdFontFamilyName);
  choices->length = strlen(SETTINGS.sdFontFamilyName);
}
size_t xp_web_schema_collect(void* p, const XpSdChoices* choices, const char* noto, const char* none) {
  auto& b = config(p);
  DictionaryRegistry::sortByName(b.dictionaries);
  size_t count = 0;
  forEachWebSetting([](void* p, SettingInfo&) { ++*static_cast<size_t*>(p); }, &count);
  b.settings.reserve(count + !b.dictionaries.empty());
  forEachSetting<false>(
      noto, none, nullptr, &b.dictionaries, [](const char*) { return true; },
      [&](SettingInfo& s) { b.settings.push_back(std::move(s)); }, choices);
  return b.settings.size();
}
void* xp_web_tls_new() { return new (std::nothrow) Tls; }
void xp_web_tls_delete(void* p) { delete static_cast<Tls*>(p); }
void xp_web_tls_header(void* p, XpWebHeader h) { tls(p).headers.emplace_back(copy(h.name), copy(h.value)); }
void* xp_web_crypto_new() { return new (std::nothrow) CryptoBuffers; }
void xp_web_crypto_delete(void* p) { delete static_cast<CryptoBuffers*>(p); }
void xp_web_life_log(XpWebLifeLog event, uint32_t value) {
  switch (event) {
    case XP_WEB_LIFE_LOG_ALREADY_RUNNING: {
      LOG_DBG("WEB", "Web server already running");
      break;
    }
    case XP_WEB_LIFE_LOG_NO_NETWORK: {
      LOG_DBG("WEB", "Cannot start webserver - no valid network (mode=%d, status=%d)", int(value), WiFi.status());
      break;
    }
    case XP_WEB_LIFE_LOG_BEFORE_BEGIN: {
      LOG_DBG("WEB", "[MEM] Free heap before begin: %d bytes", ESP.getFreeHeap());
      break;
    }
    case XP_WEB_LIFE_LOG_NETWORK: {
      LOG_DBG("WEB", "Network mode: %s", value ? "AP" : "STA");
      break;
    }
    case XP_WEB_LIFE_LOG_CREATE_HTTP: {
      LOG_DBG("WEB", "Creating web server on port %d...", 80);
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
      LOG_DBG("WEB", "Starting WebSocket server on port %d...", 81);
      break;
    }
    case XP_WEB_LIFE_LOG_WS_STARTED: {
      LOG_DBG("WEB", "WebSocket server started");
      break;
    }
    case XP_WEB_LIFE_LOG_DISCOVERY: {
      LOG_DBG("WEB", "Discovery UDP %s on port %d", value ? "enabled" : "failed", 8134);
      break;
    }
    case XP_WEB_LIFE_LOG_STARTED: {
      LOG_DBG("WEB", "Web server started on port %d", 80);
      break;
    }
    case XP_WEB_LIFE_LOG_ADDRESSES: {
      const String ipAddr = value ? WiFi.softAPIP().toString() : WiFi.localIP().toString();
      LOG_DBG("WEB", "Access at http://%s/", ipAddr.c_str());
      LOG_DBG("WEB", "WebSocket at ws://%s:%d/", ipAddr.c_str(), 81);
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
      LOG_DBG("WEB", "stop() called but already stopped (running=%d, server=%p)", 0, static_cast<void*>(nullptr));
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
      LOG_DBG("WEB", "handleClient active, server running on port %d", 80);
      break;
    }
  }
}
void xp_web_file_log(void*, uint32_t event, XpWebText a, XpWebText b) {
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
}
void xp_web_transfer_log(void*, uint32_t event, XpWebText x, XpWebText y, size_t a, size_t b, size_t c) {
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
}
void xp_web_config_log(void*, uint32_t event, size_t count, XpWebText text) {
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
}
void xp_web_plugin_log(void*, uint32_t event, XpWebText a, XpWebText b) {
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
}
void xp_web_fetch_log(void* ctx, uint32_t event, size_t bytes, uint32_t elapsed, const char* text, bool connected) {
  const auto& url = tls(ctx).url;
  switch (static_cast<XpWebFetchDiagnostic>(event)) {
    case XP_WEB_FETCH_PROGRESS:
      LOG_DBG("WEB", "Fetch %u bytes, heap %u", (unsigned)bytes, (unsigned)ESP.getFreeHeap());
      break;
    case XP_WEB_FETCH_FAILED:
      LOG_ERR("WEB", "Fetch failed after %u bytes in %lu ms: %s", (unsigned)bytes, (unsigned long)elapsed, url.c_str());
      break;
    case XP_WEB_FETCH_DONE:
      LOG_INF("WEB", "Fetch %s: %u bytes in %lu ms, browser %s: %s", text, (unsigned)bytes, (unsigned long)elapsed,
              connected ? "connected" : "disconnected", url.c_str());
      break;
  }
}
void xp_web_job_log(void*, uint32_t event, uint32_t id, XpWebText plugin, XpWebText action) {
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
}
void xp_web_font_log(void*, uint32_t event, XpWebText a, XpWebText b, size_t bytes, bool valid) {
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
}
bool xp_web_serial(void*, uint8_t* bytes) {
#if !CONFIG_IDF_TARGET_ESP32
  return esp_efuse_read_field_blob(ESP_EFUSE_USER_DATA, bytes, 256) == ESP_OK;
#else
  return false;
#endif
}
int32_t xp_web_decode(XpWebText text, uint8_t* out, size_t capacity) {
  return freeink::content::base64Decode(reinterpret_cast<const char*>(text.data), text.len, out, capacity);
}
void xp_web_setting(void* ctx, size_t index, bool readValue, XpWebSetting* out, uint16_t* labels) {
  const auto& b = config(ctx);
  const auto& s = b.settings[index];
  *out = {};
  out->key = view(s.key);
  out->hidden = s.webHidden;
  labels[0] = static_cast<uint16_t>(s.nameId);
  labels[1] = static_cast<uint16_t>(s.category);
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
    const auto enumLabels = s.enumLabels();
    out->options = s.enumStringValues.empty() ? enumLabels.size() : s.enumStringValues.size();
    out->off_on = s.enumStringValues.empty() && enumLabels.size() == 2 && enumLabels[0] == StrId::STR_STATE_OFF &&
                  enumLabels[1] == StrId::STR_STATE_ON;
  }
  out->min = s.valueRange.min;
  out->max = s.valueRange.max;
  out->step = s.valueRange.step;
  if (!readValue) return;
  if (s.type == SettingType::STRING) {
    if (!s.stringGetter && s.stringMaxLen > 0) {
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
}
XpWebText xp_web_option(void* ctx, size_t index, size_t option, uint16_t* label) {
  const auto& s = config(ctx).settings[index];
  if (!s.enumStringValues.empty()) return view(s.enumStringValues[option]);
  *label = static_cast<uint16_t>(s.enumLabels()[option]);
  return {nullptr, 0};
}
void xp_web_set_setting(void* ctx, size_t index, int32_t value, XpWebText text) {
  const auto& b = config(ctx);
  const auto& s = b.settings[index];
  if (s.type == SettingType::STRING) {
    const std::string str = copy(text);
    if (!s.stringSetter && s.stringMaxLen > 0) {
      char* ptr = reinterpret_cast<char*>(&SETTINGS) + s.stringOffset;
      strncpy(ptr, str.c_str(), s.stringMaxLen - 1);
      ptr[s.stringMaxLen - 1] = '\0';
    }
  } else if (s.valuePtr)
    SETTINGS.*(s.valuePtr) = static_cast<uint8_t>(value);
  else if (s.type == SettingType::ENUM && s.valueSetter)
    s.valueSetter(static_cast<uint8_t>(value));
}
void xp_web_relay_prepare(void* ctx, XpWebText url, XpWebText method, XpWebText body) {
  auto& b = tls(ctx);
  b.url.assign(reinterpret_cast<const char*>(url.data), url.len);
  b.method.assign(reinterpret_cast<const char*>(method.data), method.len);
  b.body.assign(reinterpret_cast<const char*>(body.data), body.len);
}
XpWebHeader xp_web_relay_header(const void* headers, size_t index) {
  const auto& h = (*static_cast<const pluginhttp::Headers*>(headers))[index];
  return {span(h.first), span(h.second)};
}
bool xp_web_relay_stream(void* ctx, uint8_t minor, XpRelaySink* sink, XpRelayPush push) {
  const auto& b = tls(ctx);

  bool complete = false, started = false;
  LOG_DBG("WEB", "Relay TLS start: heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
          (unsigned)ESP.getMaxAllocHeap());
  pluginhttp::requestStreamAwake(
      nullptr, b.url, b.method, b.body, b.headers,
      [&](int code, const pluginhttp::Headers& headers, long length) {
        const XpRelayHead head{code, static_cast<int32_t>(length), &headers, headers.size(), minor};
        started = push(sink, &head, {nullptr, 0});
        return started;
      },
      [&](const uint8_t* data, size_t len) { return push(sink, nullptr, {data, len}); }, complete,
      [] {
        resetTaskWatchdogIfSubscribed();
        return false;
      });

  return complete;
}
void xp_web_crypto_init(void* ctx) { cryptBuffers(ctx).crypto.emplace(); }
uint8_t* xp_web_crypto_buffer(void* ctx, uint32_t slot, size_t n) {
  auto& buffer = cryptBuffers(ctx).buffers[slot];
  buffer = makeUniqueNoThrow<uint8_t[]>(n);
  return buffer.get();
}
ptrdiff_t xp_web_crypto_call(void* ctx, uint32_t operation, XpWebText a, XpWebText b, XpWebText data, uint8_t* out,
                             size_t capacity) {
  auto& bridge = cryptBuffers(ctx);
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
      return c.rsaPublicEncrypt(a.data, a.len, data.data, data.len, out, capacity, &size) ? static_cast<ptrdiff_t>(size)
                                                                                          : -1;
    }
    case XP_WEB_RSA_SIGN:
      return c.rsaPrivateSignRaw(a.data, a.len, data.data, out) ? 1 : -1;
    case XP_WEB_PKCS12:
      return c.pkcs12Extract(data.data, data.len, bridge.password, &bridge.first, &bridge.second) ? 1 : -1;
  }
  return -1;
}
XpWebText xp_web_crypto_output(void* ctx, uint32_t index) {
  const auto& bytes = index == 0 ? cryptBuffers(ctx).first : cryptBuffers(ctx).second;
  return {bytes.data(), bytes.size()};
}
XpWebText xp_web_crypto_error(void* ctx) { return span(cryptBuffers(ctx).crypto->lastError); }
void xp_web_crypto_password(void* ctx, XpWebText text) {
  cryptBuffers(ctx).password.assign(reinterpret_cast<const char*>(text.data), text.len);
}
bool xp_web_crypto_encode(void* ctx, XpWebText bytes, XpWebText* output) {
  const uint8_t empty = 0;
  auto& encoded = cryptBuffers(ctx).encoded;
  encoded = base64::encode(bytes.len ? bytes.data : &empty, bytes.len);
  *output = span(encoded);
  return !(bytes.len && encoded.isEmpty()) && encoded != "-FAIL-";
}
void xp_web_crypto_clear(void* ctx) {
  auto& b = cryptBuffers(ctx);
  for (auto& buffer : b.buffers) buffer.reset();
  std::vector<uint8_t>{}.swap(b.first);
  std::vector<uint8_t>{}.swap(b.second);
  std::string{}.swap(b.password);
  b.encoded = static_cast<const char*>(nullptr);
}
void xp_web_crypto_oom(void*, const char* operation) { LOG_ERR("WEB", "OOM: crypto %s", operation); }
void xp_web_fetch_prepare(void* ctx, uint32_t field, XpWebText bytes) {
  auto& b = tls(ctx);
  auto& out = field == 0 ? b.url : field == 1 ? b.dest : b.part;
  if (field == 2) out = b.dest;
  out.append(reinterpret_cast<const char*>(bytes.data), bytes.len);
}
XpWebText xp_web_fetch_path(void* ctx, uint32_t slot) {
  const auto& b = tls(ctx);
  return span(slot == 0 ? b.url : slot == 1 ? b.dest : b.part);
}
void xp_web_fetch_directory(void*, XpWebText path) {
  Storage.ensureDirectoryExists(std::string(reinterpret_cast<const char*>(path.data), path.len).c_str());
}
XpWebFetchResult xp_web_fetch_run(void* ctx, size_t offset, const char* method, XpWebText body, void* sinkCtx,
                                  const XpWebFetchSink* callbacks) {
  auto& b = tls(ctx);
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
}
void xp_web_fetch_configure(void*, void* client, const char* agent, uint32_t timeout, bool) {
  auto& http = *static_cast<freeink::SecureHttpClient*>(client);
  http.setUserAgent(agent);
  // Preserve the SDK transport's existing trust mode (no CA bundle).
  http.setInsecure();
  http.setTimeout(timeout);
}
}  // extern "C"
