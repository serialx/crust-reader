#include "PersistableStore.h"

#include <HalStorage.h>
#include <Logging.h>
#include <ObfuscationUtils.h>
#include <StoreBridge.h>
#include <xp_settings.h>

#include <cstring>
#include <limits>

// Arduino String is address-sensitive. All operations borrow the caller's
// slot, including when a load fails before parsing.
static_assert(sizeof(String) <= 8 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));
extern "C" {
bool xp_store_exists(const char* path) { return Storage.exists(path); }
XpStoreBytes xp_store_read(const char* path, String* data) {
  *data = Storage.readFile(path);
  return {reinterpret_cast<const uint8_t*>(data->c_str()), data->length()};
}
bool xp_store_write(const char* path, String* data) { return Storage.writeFile(path, *data); }
void xp_store_log(uint32_t event, const char* path, int32_t n) {
  switch (event) {
    case 0:
      LOG_ERR("PERSIST", "Failed to write %s", path);
      break;
    case 1:
      LOG_ERR("OBF", "Base64 decode size query failed (ret=%d)", static_cast<int>(n));
      break;
    case 2:
      LOG_ERR("OBF", "Base64 decode failed (ret=%d)", static_cast<int>(n));
      break;
    case 3:
      LOG_ERR("PERSIST", "Failed to read %s (empty)", path);
      break;
    case 4: {
      constexpr const char* names[] = {"Ok", "EmptyInput", "IncompleteInput", "InvalidInput", "NoMemory", "TooDeep"};
      LOG_ERR("PERSIST", "JSON parse error in %s: %s", path, n >= 0 && n < 6 ? names[n] : "?");
      break;
    }
    default:
      break;
  }
}
void xp_store_init(void* p) { new (p) String(); }
void xp_store_destroy(String* p) { p->~String(); }
void xp_store_mkdir() { Storage.mkdir("/.crosspoint"); }
}

namespace {
struct ReaderSave {
  std::unique_lock<std::mutex> lock;
  const char* path;
  String bytes;
};
}  // namespace

void PersistableStoreBase::beginReaderSave(const char* path, void* storage, XpStoreSink* sink,
                                           XpStorePersistOps* file) const {
  static_assert(sizeof(ReaderSave) <= 12 * sizeof(uintptr_t) && alignof(ReaderSave) <= alignof(uintptr_t));
  auto* save = ::new (storage) ReaderSave{std::unique_lock(storeMutex), path, {}};
  *sink = {&save->bytes, store_bridge::append};
  *file = {save, [](void* ctx, uint32_t op) {
             auto& owner = *static_cast<ReaderSave*>(ctx);
             if (op == XP_PERSISTLEAF_WRITE) return Storage.writeFile(owner.path, owner.bytes);
             if (op == XP_PERSISTLEAF_MKDIR) Storage.mkdir("/.crosspoint");
             return true;
           }};
}
void PersistableStoreBase::endReaderSave(void* storage) { std::destroy_at(static_cast<ReaderSave*>(storage)); }

bool PersistableStoreBase::writeDocToFile(const char* path, store_bridge::Output& doc) {
  if (xp_store_write_document(path, &doc.bytes, &doc.ops)) return true;
  LOG_ERR("PERSIST", "Failed to write %s", path);
  return false;
}

// The mutex and bitfields occupy native storage until the record moves.
extern "C" void xp_store_acquire(PersistableStoreBase* store) {
  store->storeMutex.lock();
  store->resaveRequested = false;
}

extern "C" bool xp_store_release(PersistableStoreBase* store, bool ok) {
  if (ok) store->writeBlocked = false;
  const bool requested = store->resaveRequested;
  store->resaveRequested = false;
  store->storeMutex.unlock();
  return requested;
}

std::string PersistableStoreBase::extractPassword(const XpStoreJsonOps& doc, bool& needsResave) {
  bool valid = false;
  return extractPassword(doc, needsResave, std::numeric_limits<size_t>::max(), valid);
}

std::string PersistableStoreBase::extractPassword(const XpStoreJsonOps& doc, bool& needsResave, const size_t maxLength,
                                                  bool& valid) {
  bool ok = false;
  bool tooLong = false;
  std::string pass = obfuscation::deobfuscateFromBase64(store_bridge::text(doc, store_bridge::rootKey("password_obf")),
                                                        maxLength, &ok, &tooLong);
  const char* legacyPassword = store_bridge::text(doc, store_bridge::rootKey("password"));
  const size_t legacyLength = strlen(legacyPassword);
  const auto action = xp_store_password_action(ok, tooLong, legacyLength, maxLength);
  valid = action != 0;
  if (!valid) return "";
  if (action == 2) {
    pass.assign(legacyPassword, legacyLength);
    if (!pass.empty()) needsResave = true;
  }
  return pass;
}
