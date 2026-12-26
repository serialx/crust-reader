#include <PersistableStore.h>

#include "KOReaderCredentialStore.h"

struct PersistableStoreBase : PersistableStore<PersistableStoreBase> {};
#include "../../../lib/KOReaderSync/KOReaderCredentialStore.cpp"

ProtocolAccount& protocolAccount() {
  static ProtocolAccount account = [] {
    ko::init();
    return ProtocolAccount{};
  }();
  return account;
}
void ProtocolAccount::setCredentials(const std::string& a, const std::string& b) {
  ko::xp_ko_store_assign(XP_SYNC_STORE_USERNAME, 0, syncSpan(a));
  ko::xp_ko_store_assign(XP_SYNC_STORE_PASSWORD, 0, syncSpan(b));
}
void ProtocolAccount::setServerUrl(const std::string& s) {
  ko::xp_ko_store_assign(XP_SYNC_STORE_SERVER_URL, 0, syncSpan(s));
}
void ProtocolAccount::setServerType(KOReaderServerType type) {
  ko::xp_ko_store_assign(XP_SYNC_STORE_SERVER_TYPE, static_cast<uint8_t>(type), {});
}
void ProtocolAccount::setCustomHeader(unsigned i, const std::string& a, const std::string& b) {
  ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER0_NAME + i * 2, 0, syncSpan(a));
  ko::xp_ko_store_assign(XP_SYNC_STORE_HEADER0_VALUE + i * 2, 0, syncSpan(b));
}
