#pragma once
#include <xp_ffi.h>

class KOReaderCredentialStore;

// Borrowed singleton fields expire at the next edit. begin/end hold the
// existing store lock and the caller-owned 12-word save slot through write.
struct KOReaderStorage {
  static XpSyncValue storedField(const KOReaderCredentialStore&, uint32_t);
  static void assign(uint32_t, uint8_t, XpSyncSpan);

  XpSyncValue (*read)(void*, uint32_t);
  void (*write)(uint32_t, uint8_t, XpSyncSpan);
  void (*begin)(void*, XpStoreSink*, XpStorePersistOps*);
  void (*end)(void*, bool);
};
extern "C" const KOReaderStorage XP_KO_STORAGE;
