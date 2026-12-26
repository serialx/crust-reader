#include "KOReaderStorage.h"

#include <Logging.h>

#include "KOReaderCredentialStore.h"

// Only the Rust editor calls this leaf. Its choices already use valid wire values.
void KOReaderStorage::assign(uint32_t field, uint8_t value, XpSyncSpan bytes) {
  auto& s = KOREADER_STORE;
  const auto copy = [&](std::string& target) { target.assign(reinterpret_cast<const char*>(bytes.data), bytes.len); };
  switch (static_cast<XpSyncStoreField>(field)) {
    case XP_SYNC_STORE_USERNAME:
      copy(s.username);
      break;
    case XP_SYNC_STORE_PASSWORD:
      copy(s.password);
      break;
    case XP_SYNC_STORE_SERVER_URL:
      copy(s.serverUrl);
      break;
    case XP_SYNC_STORE_HEADER0_NAME:
    case XP_SYNC_STORE_HEADER1_NAME:
      copy(s.customHeaders[(field - 8) / 2].name);
      break;
    case XP_SYNC_STORE_HEADER0_VALUE:
    case XP_SYNC_STORE_HEADER1_VALUE:
      copy(s.customHeaders[(field - 9) / 2].value);
      break;
    case XP_SYNC_STORE_SERVER_TYPE:
      s.serverType = static_cast<KOReaderServerType>(value);
      break;
    case XP_SYNC_STORE_MATCH_METHOD:
      s.setMatchMethod(static_cast<DocumentMatchMethod>(value));
      break;
    case XP_SYNC_STORE_SEND_METADATA:
      s.setSendMetadata(value);
      break;
    case XP_SYNC_STORE_BEHAVIOR:
      s.syncBehavior = static_cast<KOReaderSyncBehavior>(value);
      break;
    case XP_SYNC_STORE_SYNC_CLIPPINGS:
      s.setSyncClippings(value);
      break;
    case XP_SYNC_STORE_SYNC_ON_SLEEP:
      s.setSyncOnSleep(value);
      break;
    case XP_SYNC_STORE_EXTRACTED_PASSWORD:
    case XP_SYNC_STORE_BASE_URL:
      break;
  }
}

extern "C" {
XpSyncValue xp_ko_store_read(void*, uint32_t field) { return KOReaderStorage::storedField(KOREADER_STORE, field); }
void xp_ko_store_assign(uint32_t field, uint8_t value, XpSyncSpan bytes) {
  KOReaderStorage::assign(field, value, bytes);
}
void xp_ko_save_begin(void* slot, XpStoreSink* sink, XpStorePersistOps* file) {
  KOREADER_STORE.beginReaderSave(KOReaderCredentialStore::getFilePath(), slot, sink, file);
}
void xp_ko_save_end(void* slot, bool ok) {
  if (!ok) LOG_ERR("PERSIST", "Failed to write %s", KOReaderCredentialStore::getFilePath());
  PersistableStoreBase::endReaderSave(slot);
}
}
