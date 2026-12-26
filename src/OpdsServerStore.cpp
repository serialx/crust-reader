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
  static auto& rows() { return OPDS_STORE.servers; }
  static bool blocked() { return OPDS_STORE.writeBlocked; }
  static void decoded(bool valid) { OPDS_STORE.writeBlocked = !valid; }
  static auto& mutex() { return OPDS_STORE.storeMutex; }
};

static_assert(sizeof(std::mutex) <= 8 * sizeof(uintptr_t) && alignof(std::mutex) <= alignof(uintptr_t));
static_assert(sizeof(OpdsServer) <= 48 * sizeof(uintptr_t) && alignof(OpdsServer) <= alignof(uintptr_t));
static_assert(sizeof(SETTINGS.opdsDownloadFolder) == 64);
extern "C" {
// Both calls run under the same mutex as PersistableStore::saveToFile.
void xp_servers_decoded(bool valid) { OpdsStorage::decoded(valid); }
bool xp_servers_writable() { return !OpdsStorage::blocked(); }
void xp_servers_lock(bool take) {
  auto& lock = OpdsStorage::mutex();
  if (take)
    lock.lock();
  else
    lock.unlock();
}
void xp_servers_init(OpdsServer* p) { new (p) OpdsServer{}; }
void xp_servers_destroy(OpdsServer* p) { std::destroy_at(p); }
void xp_servers_set(OpdsServer* scratch, size_t i, uint32_t f, XpStoreBytes bytes) {
  auto& value = rowField(i == SIZE_MAX ? *scratch : OpdsStorage::rows()[i], f);
  value.assign(reinterpret_cast<const char*>(bytes.data), bytes.len);
}
void xp_servers_clear() { OpdsStorage::rows().clear(); }
void xp_servers_reserve(size_t n) { OpdsStorage::rows().reserve(n); }
void xp_servers_append(OpdsServer* p) { OpdsStorage::rows().push_back(std::move(*p)); }
void xp_servers_erase(size_t i) { OpdsStorage::rows().erase(OpdsStorage::rows().begin() + i); }
void xp_servers_resave_failed() {
  LOG_ERR("PERSIST", "Failed to resave %s after format update", OpdsServerStore::getFilePath());
}
size_t xp_servers_count() { return OpdsStorage::rows().size(); }
XpStoreBytes xp_servers_field(size_t i, uint32_t f) { return store_bridge::bytes(rowField(OpdsStorage::rows()[i], f)); }
char* xp_servers_folder() { return SETTINGS.opdsDownloadFolder; }
uint8_t* xp_servers_format() { return &SETTINGS.opdsFilenameFormat; }
void xp_servers_init_visit(std::mutex* p) { new (p) std::mutex; }
void xp_servers_destroy_visit(std::mutex* p) { std::destroy_at(p); }
void xp_servers_lock_visit(std::mutex* p, bool take) {
  if (take)
    p->lock();
  else
    p->unlock();
}
void xp_servers_failed(int index, bool remove) {
  if (remove) {
    LOG_ERR("OPS", "Failed to remove OPDS server at index %d", index);
  } else if (index < 0) {
    LOG_ERR("OPS", "Failed to add OPDS server");
  } else {
    LOG_ERR("OPS", "Failed to update OPDS server at index %d", index);
  }
}
}
