// Native token and passphrase vectors lent to the Rust OPDS browser. Boot
// still loads both stores natively. No leaf here serializes, obfuscates or
// calls another Rust export; Rust writes the documents itself.
#include <HalStorage.h>
#include <Logging.h>
#include <xp_settings.h>

#include <memory>
#include <mutex>

#include "LcpPassphraseStore.h"
#include "OpdsTokenStore.h"

struct OpdsBrowserStores {
  using Token = OpdsTokenStore::Entry;
  static auto& tokens() { return OPDS_TOKENS.entries; }
  static auto& hashes() { return LCP_PASSPHRASES.entries; }
  static void tokensLock(bool take) { lock(OPDS_TOKENS.storeMutex, take); }
  static void hashesLock(bool take) { lock(LCP_PASSPHRASES.storeMutex, take); }

  static std::string& tokenField(Token& row, uint32_t field) {
    switch (field) {
      case 1:
        return row.tokens.accessToken;
      case 2:
        return row.tokens.refreshToken;
      case 3:
        return row.tokens.refreshUrl;
      default:
        return row.url;
    }
  }
  static XpStoreBytes bytes(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
  static void lock(std::mutex& m, bool take) {
    if (take)
      m.lock();
    else
      m.unlock();
  }
};

static_assert(sizeof(String) <= 8 * sizeof(uintptr_t) && alignof(String) <= alignof(uintptr_t));

using Stores = OpdsBrowserStores;
using Token = Stores::Token;
static_assert(sizeof(Token) <= 32 * sizeof(uintptr_t) && alignof(Token) <= alignof(uintptr_t));

extern "C" {
void xp_store_tokens_lock(bool take) { Stores::tokensLock(take); }
size_t xp_store_tokens_count() { return Stores::tokens().size(); }
XpStoreBytes xp_store_tokens_field(size_t i, uint32_t f) {
  return Stores::bytes(Stores::tokenField(Stores::tokens()[i], f));
}
void xp_store_tokens_set(Token* scratch, size_t i, uint32_t f, XpStoreBytes b) {
  Stores::tokenField(i == SIZE_MAX ? *scratch : Stores::tokens()[i], f)
      .assign(reinterpret_cast<const char*>(b.data), b.len);
}
void xp_store_tokens_init(Token* scratch) { new (scratch) Token{}; }
void xp_store_tokens_destroy(Token* scratch) { std::destroy_at(scratch); }
void xp_store_tokens_clear() { Stores::tokens().clear(); }
void xp_store_tokens_reserve(size_t n) { Stores::tokens().reserve(n); }
void xp_store_tokens_erase(size_t i) { Stores::tokens().erase(Stores::tokens().begin() + static_cast<ptrdiff_t>(i)); }
void xp_store_tokens_append(Token* scratch) { Stores::tokens().push_back(std::move(*scratch)); }
void xp_passphrases_lock(bool take) { Stores::hashesLock(take); }
size_t xp_passphrases_count() { return Stores::hashes().size(); }
XpStoreBytes xp_passphrases_field(size_t i, uint32_t f) {
  const auto& row = Stores::hashes()[i];
  return Stores::bytes(f == 0 ? row.provider : row.userKeyHex);
}
void xp_passphrases_put(size_t i, XpStoreBytes provider, XpStoreBytes key) {
  const std::string hash(reinterpret_cast<const char*>(key.data), key.len);
  auto& rows = Stores::hashes();
  if (i != SIZE_MAX) {
    rows[i].userKeyHex = hash;
    return;
  }
  rows.push_back({std::string(reinterpret_cast<const char*>(provider.data), provider.len), hash});
}
void xp_passphrases_erase(size_t i) { Stores::hashes().erase(Stores::hashes().begin() + static_cast<ptrdiff_t>(i)); }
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
}
