#include "OpdsServerStore.h"

#include <HalStorage.h>
#include <Logging.h>
#include <ObfuscationUtils.h>
#include <StoreBridge.h>

#include <algorithm>
#include <cstring>

#include "CrossPointSettings.h"

namespace {
template <typename T>
std::string& rowField(T& row, uint32_t field) {
  switch (field) {
    case 0:
      return row.name;
    case 1:
      return row.url;
    case 2:
      return row.username;
    case 3:
      return row.password;
    case 4:
      return row.customHeaders[0].name;
    case 5:
      return row.customHeaders[0].value;
    case 6:
      return row.customHeaders[1].name;
    case 7:
      return row.customHeaders[1].value;
    default:
      return row.name;
  }
}

}  // namespace

void OpdsServerStore::toJson(const XpStoreJsonOps& doc) const {
  store_bridge::Rows<OpdsServer, XP_STOREKIND_OPDS> rows{const_cast<std::vector<OpdsServer>&>(servers), nullptr,
                                                         rowField<OpdsServer>, nullptr};
  store_bridge::save(XP_STOREKIND_OPDS, doc, rows);
}

bool OpdsServerStore::fromJson(const XpStoreJsonOps& doc) {
  OpdsServer scratch;
  store_bridge::Rows<OpdsServer, XP_STOREKIND_OPDS> rows{servers, &scratch, rowField<OpdsServer>, nullptr};
  const auto diagnostic = +[](void* ctx, uint32_t event, size_t a, size_t b, size_t) {
    (void)ctx;
    (void)b;
    switch (event) {
      case XP_ROWEVENT_LOADED:
        LOG_DBG("OPS", "Loaded %zu OPDS servers from file", a);
        break;
      case XP_ROWEVENT_RESAVE:
        LOG_DBG("OPS", "Resaving JSON with obfuscated passwords");
        break;
      default:
        break;
    }
  };
  if (store_bridge::load(XP_STOREKIND_OPDS, doc, rows, diagnostic)) requestResave();
  return true;
}

bool OpdsServerStore::addServer(const OpdsServer& server) {
  if (!xp_store_index_action(servers.size(), 0, true)) {
    LOG_DBG("OPS", "Cannot add more servers, limit of %zu reached", MAX_SERVERS);
    return false;
  }

  servers.push_back(server);
  LOG_DBG("OPS", "Added server: %s", server.name.c_str());
  return saveToFile();
}

bool OpdsServerStore::updateServer(size_t index, const OpdsServer& server) {
  if (!xp_store_index_action(servers.size(), index, false)) {
    return false;
  }

  servers[index] = server;
  LOG_DBG("OPS", "Updated server: %s", server.name.c_str());
  return saveToFile();
}

bool OpdsServerStore::removeServer(size_t index) {
  if (!xp_store_index_action(servers.size(), index, false)) {
    return false;
  }

  LOG_DBG("OPS", "Removed server: %s", servers[index].name.c_str());
  servers.erase(servers.begin() + static_cast<ptrdiff_t>(index));
  return saveToFile();
}

const OpdsServer* OpdsServerStore::getServer(size_t index) const {
  if (!xp_store_index_action(servers.size(), index, false)) {
    return nullptr;
  }
  return &servers[index];
}

std::vector<HttpDownloader::Header> OpdsServer::activeCustomHeaders() const {
  std::vector<HttpDownloader::Header> active;
  active.reserve(MAX_CUSTOM_HEADERS);
  for (const auto& header : customHeaders) {
    if (!header.name.empty()) active.emplace_back(header.name, header.value);
  }
  return active;
}

// Each visit has a private mutex for row replacement and publication.
// The existing store mutex separately serializes SD operations.

struct OpdsStorage {
  void (*lock)(bool);
  bool (*exists)();
  XpStoreBytes (*read)(void*);
  bool (*write)(void*);
  void (*init)(OpdsServer*);
  void (*destroy)(OpdsServer*);
  size_t (*count)();
  XpStoreBytes (*field)(size_t, uint32_t);
  void (*set)(OpdsServer*, size_t, uint32_t, XpStoreBytes);
  void (*clear)();
  void (*reserve)(size_t);
  void (*reset)(OpdsServer*);
  void (*append)(OpdsServer*);
  void (*erase)(size_t);
  char* (*folder)();
  uint8_t* (*format)();
  void (*resaveFailed)();
  void (*initVisit)(std::mutex*);
  void (*destroyVisit)(std::mutex*);
  void (*lockVisit)(std::mutex*, bool);
  void (*failed)(int, bool);
  static constexpr OpdsStorage make();
};

static_assert(sizeof(std::mutex) <= 8 * sizeof(uintptr_t) && alignof(std::mutex) <= alignof(uintptr_t));
static_assert(sizeof(OpdsServer) <= 48 * sizeof(uintptr_t) && alignof(OpdsServer) <= alignof(uintptr_t));
static_assert(sizeof(SETTINGS.opdsDownloadFolder) == 64);
constexpr OpdsStorage OpdsStorage::make() {
  return {[](bool take) {
            auto& lock = OPDS_STORE.storeMutex;
            if (take)
              lock.lock();
            else
              lock.unlock();
          },
          [] { return Storage.exists(OpdsServerStore::getFilePath()); },
          [](void* p) {
            auto& data = *static_cast<String*>(p);
            data = Storage.readFile(OpdsServerStore::getFilePath());
            return XpStoreBytes{reinterpret_cast<const uint8_t*>(data.c_str()), data.length()};
          },
          [](void* p) { return Storage.writeFile(OpdsServerStore::getFilePath(), *static_cast<String*>(p)); },
          [](OpdsServer* p) { new (p) OpdsServer{}; },
          [](OpdsServer* p) { std::destroy_at(p); },
          [] { return OPDS_STORE.servers.size(); },
          [](size_t i, uint32_t f) {
            const auto& value = rowField(OPDS_STORE.servers[i], f);
            return XpStoreBytes{reinterpret_cast<const uint8_t*>(value.c_str()), value.size()};
          },
          [](OpdsServer* scratch, size_t i, uint32_t f, XpStoreBytes bytes) {
            auto& value = rowField(i == SIZE_MAX ? *scratch : OPDS_STORE.servers[i], f);
            value.assign(reinterpret_cast<const char*>(bytes.data), bytes.len);
          },
          [] { OPDS_STORE.servers.clear(); },
          [](size_t n) { OPDS_STORE.servers.reserve(n); },
          [](OpdsServer* p) {
            std::destroy_at(p);
            new (p) OpdsServer{};
          },
          [](OpdsServer* p) { OPDS_STORE.servers.push_back(std::move(*p)); },
          [](size_t i) { OPDS_STORE.servers.erase(OPDS_STORE.servers.begin() + i); },
          [] { return SETTINGS.opdsDownloadFolder; },
          [] { return &SETTINGS.opdsFilenameFormat; },
          [] { LOG_ERR("PERSIST", "Failed to resave %s after format update", OpdsServerStore::getFilePath()); },
          [](std::mutex* p) { new (p) std::mutex; },
          [](std::mutex* p) { std::destroy_at(p); },
          [](std::mutex* p, bool take) {
            if (take)
              p->lock();
            else
              p->unlock();
          },
          [](int index, bool remove) {
            if (remove) {
              LOG_ERR("OPS", "Failed to remove OPDS server at index %d", index);
            } else if (index < 0) {
              LOG_ERR("OPS", "Failed to add OPDS server");
            } else {
              LOG_ERR("OPS", "Failed to update OPDS server at index %d", index);
            }
          }};
}
extern "C" const OpdsStorage XP_OPDS_STORAGE = OpdsStorage::make();
