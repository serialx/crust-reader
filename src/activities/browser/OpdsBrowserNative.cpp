// Native leaves of the Rust OPDS browser: SD, settings, SDK crypto, log
// lines and the native details page. None of them reaches a Rust export
// or takes a callback.
#include "OpdsBrowserNative.h"

#include <HalStorage.h>
#include <LcpLicense.h>
#include <Logging.h>
#include <Memory.h>
#include <WolfsslCrypto.h>

#include <memory>
#include <new>
#include <string>

#include "activities/util/DetailsSurface.h"

// Injected from CI secrets into official release builds; self-compiled
// firmware carries the empty default and does everything except LCP.
// Deliberately a plain constant: this is effort asymmetry with per-release
// rotation, not a trust boundary (see /enroll on the service side).
#ifndef FREEINK_LCP_RELEASE_KEY
#define FREEINK_LCP_RELEASE_KEY ""
#endif

namespace {
constexpr char RELEASE_KEY[] = FREEINK_LCP_RELEASE_KEY;
constexpr const char* LCP_ENROLL_URL = "https://lcp.freeink.org/enroll";
}  // namespace

const XpOpdsBrowser XP_OPDS_BROWSER{
    [](const uint8_t* pass, size_t len, uint8_t* out) {
      freeink::content::WolfsslCrypto crypto;
      freeink::content::lcpUserKey(crypto, reinterpret_cast<const char*>(pass), len, out);
    },
    [](uint8_t* keys) -> size_t {
      if constexpr (sizeof(RELEASE_KEY) == 1) return 0;
      freeink::content::WolfsslCrypto crypto;
      return crypto.x25519MakeKey(keys, keys + 32);
    },
    [](const uint8_t* devicePrivate, const uint8_t* decoded, uint8_t* out) {
      freeink::content::WolfsslCrypto crypto;
      return freeink::content::lcpUnwrapContentKey(crypto, devicePrivate, decoded, decoded + 32, decoded + 44,
                                                   decoded + 76, out);
    },
    freeink::content::LCP_FULFILL_URL,
    freeink::content::LCP_UNLOCK_URL,
    LCP_ENROLL_URL,
    RELEASE_KEY,
};

extern "C" bool xp_opds_open(void* slot, const char* path) {
  return Storage.openFileForRead("OPDS", path, *static_cast<HalFile*>(slot));
}

extern "C" bool xp_opds_ensure(const char* path) { return Storage.ensureDirectoryExists(path); }
extern "C" bool xp_opds_clear_directory(const char* path) { return Storage.removeDir(path); }

extern "C" const char* xp_opds_version() {
#if defined(FREEINK_NET_WOLFSSL)
  return CROSSPOINT_VERSION;
#else
  return nullptr;
#endif
}
extern "C" bool xp_opds_cover_taken() { return takeDetailsCover(); }
