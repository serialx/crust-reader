// Native leaves for the Rust plugin owners (app/catalog/plugins). Each leaf
// is the HalStorage or WiFi call the native activities made, unchanged.
// No leaf calls into Rust.
#include <HalStorage.h>
#include <WString.h>
#include <WiFi.h>
#include <xp_plugin_physical.h>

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
};
