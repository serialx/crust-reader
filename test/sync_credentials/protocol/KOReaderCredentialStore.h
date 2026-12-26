#pragma once
#define XP_KO_RECORD
#include "../../../lib/KOReaderSync/KOReaderCredentialStore.h"
#undef KOREADER_STORE

// Seed the very same backing slots as startup without a card on loopback.
struct ProtocolAccount : ko::View {
  static void setCredentials(const std::string&, const std::string&);
  static void setCustomHeader(unsigned, const std::string&, const std::string&);
  static void setServerUrl(const std::string&);
  static void setServerType(KOReaderServerType);
};
ProtocolAccount& protocolAccount();
#define KOREADER_STORE protocolAccount()
