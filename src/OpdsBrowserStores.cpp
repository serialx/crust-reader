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
  void (*tokensLock)(bool);
  size_t (*tokensCount)();
  XpStoreBytes (*tokensField)(size_t, uint32_t);
  void (*tokensSet)(Token*, size_t, uint32_t, XpStoreBytes);
  void (*tokensScratch)(Token*, bool);
  void (*tokensEdit)(Token*, uint32_t, size_t);
  void (*passphrasesLock)(bool);
  size_t (*passphrasesCount)();
  XpStoreBytes (*passphrasesField)(size_t, uint32_t);
  void (*passphrasesPut)(size_t, XpStoreBytes, XpStoreBytes);
  void (*passphrasesErase)(size_t);
  bool (*exists)(const char*);
  XpStoreBytes (*read)(const char*, String*);
  bool (*write)(const char*, String*);
  void (*log)(uint32_t, const char*, int32_t);
  static constexpr OpdsBrowserStores make();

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

constexpr OpdsBrowserStores OpdsBrowserStores::make() {
  // The Rust caller lends a 32-word scratch row (settings/browser.rs).
  static_assert(sizeof(Token) <= 32 * sizeof(uintptr_t) && alignof(Token) <= alignof(uintptr_t));
  return {
      [](bool take) { lock(OPDS_TOKENS.storeMutex, take); },
      [] { return OPDS_TOKENS.entries.size(); },
      [](size_t i, uint32_t f) { return bytes(tokenField(OPDS_TOKENS.entries[i], f)); },
      [](Token* scratch, size_t i, uint32_t f, XpStoreBytes b) {
        tokenField(i == SIZE_MAX ? *scratch : OPDS_TOKENS.entries[i], f)
            .assign(reinterpret_cast<const char*>(b.data), b.len);
      },
      [](Token* scratch, bool construct) {
        if (construct)
          new (scratch) Token{};
        else
          std::destroy_at(scratch);
      },
      [](Token* scratch, uint32_t op, size_t n) {
        auto& rows = OPDS_TOKENS.entries;
        switch (op) {
          case XP_ROWEDIT_CLEAR:
            rows.clear();
            break;
          case XP_ROWEDIT_RESERVE:
            rows.reserve(n);
            break;
          case XP_ROWEDIT_RESETSCRATCH:
            std::destroy_at(scratch);
            new (scratch) Token{};
            break;
          case XP_ROWEDIT_ERASE:
            rows.erase(rows.begin() + static_cast<ptrdiff_t>(n));
            break;
          case XP_ROWEDIT_APPENDMOVE:
            rows.push_back(std::move(*scratch));
            break;
          default:
            break;
        }
      },
      [](bool take) { lock(LCP_PASSPHRASES.storeMutex, take); },
      [] { return LCP_PASSPHRASES.entries.size(); },
      [](size_t i, uint32_t f) {
        const auto& row = LCP_PASSPHRASES.entries[i];
        return bytes(f == 0 ? row.provider : row.userKeyHex);
      },
      [](size_t i, XpStoreBytes provider, XpStoreBytes key) {
        const std::string hash(reinterpret_cast<const char*>(key.data), key.len);
        auto& rows = LCP_PASSPHRASES.entries;
        if (i != SIZE_MAX) {
          rows[i].userKeyHex = hash;
          return;
        }
        rows.push_back({std::string(reinterpret_cast<const char*>(provider.data), provider.len), hash});
      },
      [](size_t i) { LCP_PASSPHRASES.entries.erase(LCP_PASSPHRASES.entries.begin() + static_cast<ptrdiff_t>(i)); },
      [](const char* path) { return Storage.exists(path); },
      [](const char* path, String* data) {
        *data = Storage.readFile(path);
        return XpStoreBytes{reinterpret_cast<const uint8_t*>(data->c_str()), data->length()};
      },
      [](const char* path, String* data) { return Storage.writeFile(path, *data); },
      [](uint32_t event, const char* path, int32_t n) {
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
            constexpr const char* names[] = {"Ok",           "EmptyInput", "IncompleteInput",
                                             "InvalidInput", "NoMemory",   "TooDeep"};
            LOG_ERR("PERSIST", "JSON parse error in %s: %s", path, n >= 0 && n < 6 ? names[n] : "?");
            break;
          }
          default:
            break;
        }
      },
  };
}
extern "C" const OpdsBrowserStores XP_OPDS_STORES = OpdsBrowserStores::make();
