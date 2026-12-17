#include "WifiCredentialStore.h"

#include <HalStorage.h>
#include <Logging.h>
#include <ObfuscationUtils.h>
#include <mbedtls/base64.h>

#include <mutex>

namespace {
enum class Event : uint32_t {
  Full = 9,
  Updated = 10,
  Added = 11,
  Removed = 12,
  Empty = 13,
  Parse = 14,
  Write = 15,
  Resave = 16,
  Query = 17,
  Decode = 18,
};
void diagnostic(uint32_t event, size_t a, size_t b) {
  switch (event) {
    case XP_ROWEVENT_INVALIDLENGTH:
      LOG_ERR("WCS", "Discarding corrupted password (invalid length)");
      break;
    case XP_ROWEVENT_OVERSIZELENGTH:
      LOG_ERR("WCS", "Discarding oversized password (%zu bytes)", a);
      break;
    case XP_ROWEVENT_OVERSIZEPASSWORD:
      LOG_ERR("WCS", "Discarding oversized password");
      break;
    case XP_ROWEVENT_LENGTHMISMATCH:
      LOG_ERR("WCS", "Discarding corrupted password (expected %zu bytes, decoded %zu)", a, b);
      break;
    case XP_ROWEVENT_CHECKSUMMISMATCH:
      LOG_ERR("WCS", "Discarding corrupted password (checksum mismatch)");
      break;
    case XP_ROWEVENT_INVALIDCHECKSUM:
      LOG_ERR("WCS", "Discarding corrupted password (invalid checksum)");
      break;
    case XP_ROWEVENT_LOADED:
      LOG_DBG("WCS", "Loaded %zu WiFi credentials from file", a);
      break;
    case XP_ROWEVENT_RESAVE:
      LOG_DBG("WCS", "Resaving JSON with obfuscated passwords");
      break;
  }
  switch (static_cast<Event>(event)) {
    case Event::Full:
      LOG_DBG("WCS", "Cannot add more networks, limit of %zu reached", a);
      break;
    case Event::Updated:
      LOG_DBG("WCS", "Updated credentials");
      break;
    case Event::Added:
      LOG_DBG("WCS", "Added credentials");
      break;
    case Event::Removed:
      LOG_DBG("WCS", "Removed credentials");
      break;
    case Event::Empty:
      LOG_ERR("PERSIST", "Failed to read %s (empty)", wifi_store::path);
      break;
    case Event::Parse: {
      constexpr const char* names[] = {"Ok", "EmptyInput", "IncompleteInput", "InvalidInput", "NoMemory", "TooDeep"};
      LOG_ERR("PERSIST", "JSON parse error in %s: %s", wifi_store::path, names[a]);
      break;
    }
    case Event::Write:
      LOG_ERR("PERSIST", "Failed to write %s", wifi_store::path);
      break;
    case Event::Resave:
      LOG_ERR("PERSIST", "Failed to resave %s after format update", wifi_store::path);
      break;
    case Event::Query:
      LOG_ERR("OBF", "Base64 decode size query failed (ret=%d)", static_cast<int>(a));
      break;
    case Event::Decode:
      LOG_ERR("OBF", "Base64 decode failed (ret=%d)", static_cast<int>(a));
      break;
  }
}
}  // namespace
static_assert(sizeof(String) <= 8 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));
const XpWifiStorage XP_WIFI_STORAGE{
    [](bool file, bool acquire) {
      static std::mutex locks[2];
      auto& mutex = locks[file];
      if (acquire)
        mutex.lock();
      else
        mutex.unlock();
    },
    [](void* p) { new (p) String(); },
    [](void* p) { static_cast<String*>(p)->~String(); },
    [] { return Storage.exists(wifi_store::path); },
    [](void* p) {
      auto& data = *static_cast<String*>(p);
      data = Storage.readFile(wifi_store::path);
      return wifi_store::bytes({data.c_str(), data.length()});
    },
    [] { Storage.mkdir("/.crosspoint"); },
    [](void* p, const uint8_t* data, size_t n) {
      return static_cast<String*>(p)->concat(reinterpret_cast<const char*>(data), n) != 0;
    },
    [](void* p) { return Storage.writeFile(wifi_store::path, *static_cast<String*>(p)); },
    obfuscation::getHwKey,
    mbedtls_base64_encode,
    mbedtls_base64_decode,
    diagnostic};
