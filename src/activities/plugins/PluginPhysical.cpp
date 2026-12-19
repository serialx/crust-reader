// Native leaves for the Rust plugin owners (app/catalog/plugins). Each leaf
// is the HalStorage, settings, event or transport call the native activities
// made, unchanged. No leaf calls into Rust.
#include <HalStorage.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <MD5Builder.h>
#include <SecureHttpClient.h>
#include <WString.h>
#include <WiFi.h>
#include <esp_heap_caps.h>
#include <xp_hal.h>
#include <xp_plugin_physical.h>

#include <climits>
#include <cstring>
#include <new>
#include <string>

#include "CrossPointSettings.h"
#include "activities/reader/DefinitionPayload.h"
#include "util/FirmwareIdentity.h"
#include "util/PluginEvents.h"
#include "util/PluginHttp.h"

namespace {
HalFile& file(void* handle) { return *static_cast<HalFile*>(handle); }
std::string text(const XpPluginSpan span) { return {reinterpret_cast<const char*>(span.data), span.len}; }

// The strings the exchange borrows live beside it, in the caller's storage.
struct Request {
  std::string url, method, body, dest;
  pluginhttp::Headers headers;
  alignas(8) unsigned char exchange[XP_PLUGIN_EXCHANGE_WORDS * sizeof(void*)];
};
static_assert(sizeof(Request) <= sizeof(XpPluginRequestStorage) && alignof(Request) <= 8);

// readFileToString's context, kept until the transfer is released.
struct Readme {
  std::string title, text;
  XpDefinitionNativeTransfer transfer;
  const char* path;
  HalFile file;
  size_t size;
  XpHalReadServices services;
};
static_assert(sizeof(Readme) <= sizeof(XpPluginReadmeStorage) && alignof(Readme) <= 8);
// A plain paged text view, not the book reader. Capped: a README is setup
// notes, not a book, and lives in RAM here.
constexpr size_t MAX_README_BYTES = 16 * 1024;
}  // namespace

const XpPluginPhysical XP_PLUGIN_PHYSICAL{
    .exists = [](const char* path) { return Storage.exists(path); },
    .mkdir = [](const char* path) { return Storage.mkdir(path); },
    .remove = [](const char* path) { return Storage.remove(path); },
    .rmdir = [](const char* path) { return Storage.rmdir(path); },
    .write =
        [](const char* path, const uint8_t* bytes, size_t length) {
          String text;
          return text.concat(reinterpret_cast<const char*>(bytes), length) && Storage.writeFile(path, text);
        },
    .replace = [](const char* from, const char* to) { return Storage.replaceFile(from, to); },
    .radio_off =
        [] {
          WiFi.disconnect(true);
          WiFi.mode(WIFI_OFF);
        },
    .open = [](const char* path, bool read) -> void* {
      auto* handle = new (std::nothrow) HalFile();
      if (!handle) return nullptr;
      if (read ? !Storage.openFileForRead("PCAT", path, *handle) : !(*handle = Storage.open(path))) {
        delete handle;
        return nullptr;
      }
      return handle;
    },
    .is_directory = [](void* handle) { return file(handle).isDirectory(); },
    .size = [](void* handle) { return file(handle).fileSize(); },
    .read = [](void* handle, uint8_t* buffer, size_t length) -> int32_t { return file(handle).read(buffer, length); },
    .next =
        [](void* directory, char* name, size_t capacity, bool* isDirectory) {
          HalFile entry = file(directory).openNextFile();
          if (!entry) return false;
          *isDirectory = entry.isDirectory();
          if (!entry.getName(name, capacity)) name[0] = '\0';
          return true;
        },
    .close = [](void* handle) { delete static_cast<HalFile*>(handle); },
    .remove_dir = [](const char* path) { return Storage.removeDir(path); },
    .plugins_enabled = [] { return SETTINGS.pluginsEnabled != 0; },
    .hub_hidden = [] { return SETTINGS.pluginHubPromptHidden != 0; },
    .hub_prompt = [] { return &SETTINGS.pluginHubPromptHidden; },
    .md5 =
        [](const uint8_t* bytes, size_t length, char out[33]) {
          MD5Builder md5;
          md5.begin();
          md5.add(bytes, length);
          md5.calculate();
          md5.getChars(out);
        },
    .library = [](void* storage, uint8_t** dirty) -> const void* { return library::dirtyServices(storage, dirty); },
    .event_codec = pluginevents::eventCodec,
    .event_append = pluginevents::eventAppend,
    .subscribers = pluginevents::subscriptionView,
    .session = [](bool reuse) -> void* {
      auto* session = new (std::nothrow) freeink::SecureHttpClient();
      if (session && reuse) session->setReuse(true);
      return session;
    },
    .close_session = [](void* session) { delete static_cast<freeink::SecureHttpClient*>(session); },
    .request =
        [](XpPluginRequestStorage* storage, void* session, XpPluginSpan url, XpPluginSpan method, XpPluginSpan body,
           const XpPluginHeader* headers, size_t count, size_t limit, const char* dest, XpPluginTransport* transport) {
          auto* const r = new (storage) Request{text(url), text(method), text(body), dest ? dest : "", {}, {}};
          r->headers.reserve(count);
          for (size_t i = 0; i < count; ++i) r->headers.emplace_back(text(headers[i].key), text(headers[i].value));
          static const std::function<bool()> none;
          return pluginhttp::prepareRequest(r->exchange, r->url, r->method, r->body, r->headers, limit,
                                            dest ? r->dest.c_str() : nullptr, none, {}, *transport,
                                            static_cast<freeink::SecureHttpClient*>(session));
        },
    .release =
        [](XpPluginRequestStorage* storage) {
          auto* r = reinterpret_cast<Request*>(storage);
          pluginhttp::releaseExchange(r->exchange);
          r->~Request();
        },
    .readme = [](XpPluginReadmeStorage* storage, const char* path, XpPluginSpan title) -> const void* {
      auto* const r = new (storage) Readme{text(title), {}, {}, path, {}, 0, {}};
      r->services = {r,
                     [](void* raw) {
                       auto& c = *static_cast<Readme*>(raw);
                       return Storage.openFileForRead("PCAT", c.path, c.file);
                     },
                     [](void* raw) { return static_cast<Readme*>(raw)->file.isDirectory(); },
                     [](void* raw) {
                       auto& c = *static_cast<Readme*>(raw);
                       c.size = c.file.fileSize();
                       return c.size;
                     },
                     [](void*) { return heap_caps_get_largest_free_block(MALLOC_CAP_8BIT); },
                     [](void* raw, size_t size) -> int32_t {
                       auto& c = *static_cast<Readme*>(raw);
                       c.text.resize(size);
                       return c.file.read(c.text.data(), size);
                     }};
      return &r->services;
    },
    .readme_done = [](XpPluginReadmeStorage* storage, uint32_t result) -> void* {
      auto& r = *reinterpret_cast<Readme*>(storage);
      if (r.file.isOpen()) r.file.close();
      if (result == 2) {
        LOG_ERR("PCAT", "readFileToString OOM: %u bytes for %s", static_cast<unsigned>(r.size), r.path);
      }
      if (result != 1) {
        LOG_ERR("PCAT", "README unreadable, empty, or over %u bytes: %s", static_cast<unsigned>(MAX_README_BYTES),
                r.path);
        return nullptr;
      }
      r.transfer.title = &r.title;
      r.transfer.text.move = &r.text;
      r.transfer.kind = XpDefinitionNativeTransfer::TextKind::Move;
      return &r.transfer;
    },
    .release_readme = [](XpPluginReadmeStorage* storage) { reinterpret_cast<Readme*>(storage)->~Readme(); },
    .family = firmwareidentity::FAMILY,
    .version = CROSSPOINT_VERSION,
    .capabilities = firmwareidentity::PLUGIN_CAPABILITIES,
    .api = firmwareidentity::PLUGIN_API_VERSION,
};
