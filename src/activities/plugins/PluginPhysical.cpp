// Native leaves for the Rust plugin owners (app/catalog/plugins). Each leaf
// is the HalStorage, settings, event or transport call the native activities
// made, unchanged. No leaf calls into Rust.
#include <HalStorage.h>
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

namespace {
HalFile& file(void* handle) { return *static_cast<HalFile*>(handle); }
std::string text(const XpPluginSpan span) { return {reinterpret_cast<const char*>(span.data), span.len}; }

#ifndef ARDUINO
#include "../../../test/plugin_policy/edges/title.inc"
}  // namespace
#else
struct ReadmeTitle {
  std::string title;
  XpDefinitionNativeTransfer transfer;
};
static_assert(sizeof(ReadmeTitle) <= 12 * sizeof(uintptr_t) && alignof(ReadmeTitle) <= 8);
}  // namespace

extern "C" {
void xp_readme_init(void* slot, XpPluginSpan title) { new (slot) ReadmeTitle{text(title), {}}; }
void* xp_readme_transfer(ReadmeTitle* r, void* contents) {
  r->transfer.title = &r->title;
  r->transfer.text.move = static_cast<std::string*>(contents);
  r->transfer.kind = XpDefinitionNativeTransfer::TextKind::Move;
  return &r->transfer;
}
void xp_readme_drop(ReadmeTitle* r) { r->~ReadmeTitle(); }
}
#endif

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
#ifndef ARDUINO
    .event_codec = pluginevents::eventCodec,
    .event_append = pluginevents::eventAppend,
    .subscribers = pluginevents::subscriptionView,
#endif
    .session = [](bool reuse) -> void* {
      auto* session = new (std::nothrow) freeink::SecureHttpClient();
      if (session && reuse) session->setReuse(true);
      return session;
    },
    .close_session = [](void* session) { delete static_cast<freeink::SecureHttpClient*>(session); },
#ifndef ARDUINO
#include "../../../test/plugin_policy/edges/readme.inc"
#endif
    .family = firmwareidentity::FAMILY,
    .version = CROSSPOINT_VERSION,
    .capabilities = firmwareidentity::PLUGIN_CAPABILITIES,
    .api = firmwareidentity::PLUGIN_API_VERSION,
};
