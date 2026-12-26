#pragma once
#if !defined(ARDUINO) && !defined(XP_KO_RECORD)
#include "../../test/sync_credentials/frozen/KOReaderCredentialStore.h"
#else
#include <HttpHeader.h>

#include <array>
#include <cstdint>
#include <new>

#include "KOReaderAccount.h"

// Document matching method for KOReader sync
enum class DocumentMatchMethod : uint8_t {
  FILENAME = 0,  // Match by filename (simpler, works across different file sources)
  BINARY = 1,    // Match by partial MD5 of file content (more accurate, but files must be identical)
};

// How manual "Sync Progress" resolves differences after fetching remote progress.
enum class KOReaderSyncBehavior : uint8_t {
  ASK_EVERY_TIME = 0,  // Preserve legacy behavior: always show Apply/Upload choices.
  SMART = 1,           // Auto-resolve simple cases using furthest progress.
};

// Protocol family/capability profile selected for the configured sync server.
enum class KOReaderServerType : uint8_t {
  CROSSPOINT = 0,  // CrossPoint protocol extensions, including rich position.
  KOSYNC = 1,      // Strict standard KOSync payloads.
  OTHER = 2,       // Compatible custom servers that accept CrossPoint-style extensions.
};

namespace ko {
struct Text {
  std::string username, password, serverUrl;
  std::array<HttpHeader, 2> headers;
};
static_assert(sizeof(Text) <= 42 * sizeof(uintptr_t) && alignof(Text) <= alignof(uintptr_t));
inline Text& text() { return *std::launder(reinterpret_cast<Text*>(binding->slots)); }

// Stateless SDK view. No values survive a read or an edit here.
struct View {
  static const std::string& getUsername() { return text().username; }
  static const std::string& getPassword() { return text().password; }
  static const std::string& getServerUrl() { return text().serverUrl; }
  static const auto& getCustomHeaders() { return text().headers; }
  static bool hasCredentials() { return !getUsername().empty() && !getPassword().empty(); }
  static KOReaderServerType getServerType() { return static_cast<KOReaderServerType>(binding->options[0]); }
  static bool getSyncClippings() { return binding->options[3]; }
  static std::string getMd5Password();
  static std::string getBasicAuthorization();
  static std::string getBaseUrl();
};
void load();
}  // namespace ko
#define KOREADER_STORE \
  ko::View {}
#endif
