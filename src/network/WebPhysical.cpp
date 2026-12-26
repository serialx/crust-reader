// Synchronous platform operations for the loop task. The HTTP connection,
// routing, framing and request lifetime belong to the Rust session.
#include <BoardConfig.h>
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
// WolfsslCrypto.h includes the SDK's local Crypto.h. An angle include can pick BLE Mesh's crypto.h.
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
#include "ReaderFontSizes.h"
#include "SdCardFontSystem.h"
#include "util/FirmwareIdentity.h"
#include "util/PluginHttp.h"
#include "util/PluginLocations.h"
#include "util/TaskWatchdog.h"
extern MappedInputManager mappedInputManager;

namespace {
XpWebText span(const std::string& value) { return {reinterpret_cast<const uint8_t*>(value.data()), value.size()}; }
XpWebText span(const String& value) { return {reinterpret_cast<const uint8_t*>(value.c_str()), value.length()}; }
XpWebText view(const char* value) { return {reinterpret_cast<const uint8_t*>(value), value ? strlen(value) : 0}; }
std::string copy(XpWebText v) { return {v.len ? reinterpret_cast<const char*>(v.data) : "", v.len}; }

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
  out->name = span(entry.name);
  out->dir = span(entry.dir);
  return PluginLocations::samplePlugin(b.storage, i, &out->js, &out->device, &out->manifest);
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
bool xp_web_file_digest(XpSdFileSlot* slot, char* hex) {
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
  digest.getChars(hex);
  return true;
}
void* xp_web_tls_new() { return new (std::nothrow) Tls; }
void xp_web_tls_delete(void* p) { delete static_cast<Tls*>(p); }
void xp_web_tls_header(void* p, XpWebHeader h) { tls(p).headers.emplace_back(copy(h.name), copy(h.value)); }
void* xp_web_crypto_new() { return new (std::nothrow) CryptoBuffers; }
void xp_web_crypto_delete(void* p) { delete static_cast<CryptoBuffers*>(p); }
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

  bool complete = false;
  LOG_DBG("WEB", "Relay TLS start: heap %u, max block %u", (unsigned)ESP.getFreeHeap(),
          (unsigned)ESP.getMaxAllocHeap());
  pluginhttp::requestStreamAwake(
      nullptr, b.url, b.method, b.body, b.headers,
      [&](int code, const pluginhttp::Headers& headers, long length) {
        const XpRelayHead head{code, static_cast<int32_t>(length), &headers, headers.size(), minor};
        return push(sink, &head, {nullptr, 0});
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
                                  const XpWebFetchSink* callbacks, bool resumable) {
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
  if (!resumable) return single(b, method, body, sink, poll, configure);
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
