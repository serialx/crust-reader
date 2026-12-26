#include "LcpPassphraseStore.h"

#include <Logging.h>
#include <StoreBridge.h>

#include <algorithm>

namespace {
template <class T>
std::string& field(T& row, uint32_t id) {
  return id ? row.userKeyHex : row.provider;
}
}  // namespace

void LcpPassphraseStore::toJson(const XpStoreJsonOps& doc) const {
  store_bridge::Rows<Entry, XP_STOREKIND_PASSPHRASES> rows{const_cast<std::vector<Entry>&>(entries), nullptr,
                                                           field<Entry>};
  store_bridge::save(XP_STOREKIND_PASSPHRASES, doc, rows);
}

bool LcpPassphraseStore::fromJson(const XpStoreJsonOps& doc) {
  Entry scratch;
  store_bridge::Rows<Entry, XP_STOREKIND_PASSPHRASES> rows{entries, &scratch, field<Entry>};
  store_bridge::load(XP_STOREKIND_PASSPHRASES, doc, rows, nullptr);
  LOG_DBG("LCPPASS", "Loaded %zu LCP passphrase entries", entries.size());
  return true;
}

std::string LcpPassphraseStore::get(const std::string& provider) const {
  const auto it =
      std::find_if(entries.begin(), entries.end(), [&](const Entry& entry) { return entry.provider == provider; });
  return it == entries.end() ? std::string{} : it->userKeyHex;
}

bool LcpPassphraseStore::put(const std::string& provider, const std::string& userKeyHex) {
  const auto it = std::find_if(entries.begin(), entries.end(), [&](const Entry& e) { return e.provider == provider; });

  if (userKeyHex.empty()) {
    if (it == entries.end()) return true;
    entries.erase(it);
    return saveToFile();
  }

  if (it != entries.end()) {
    if (it->userKeyHex == userKeyHex) return true;  // unchanged: skip the SD write
    it->userKeyHex = userKeyHex;
    return saveToFile();
  }

  if (entries.size() >= MAX_PROVIDERS) {
    // Full: evict the oldest entry so a new library can still be remembered.
    entries.erase(entries.begin());
  }
  entries.push_back(Entry{provider, userKeyHex});
  return saveToFile();
}
