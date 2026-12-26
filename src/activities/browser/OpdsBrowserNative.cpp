// Native leaves of the Rust OPDS browser: SD, settings, SDK crypto, log
// lines and the native details page. None of them reaches a Rust export
// or takes a callback.
#include "OpdsBrowserNative.h"

#include <HalStorage.h>
#include <LcpLicense.h>
#include <LibraryBuilder.h>
#include <Logging.h>
#include <Memory.h>
#include <Util.h>
#include <WolfsslCrypto.h>
#include <base64.h>

#include <algorithm>
#include <cstring>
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

using freeink::content::LcpLicense;
static_assert(sizeof(LcpLicense) <= 48 * sizeof(uintptr_t) && alignof(LcpLicense) <= alignof(uintptr_t));

XpOpdsText text(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
}  // namespace

const XpOpdsBrowser XP_OPDS_BROWSER{
    [](void* block, const uint8_t* json, size_t len) {
      auto* license = new (block) LcpLicense{};
      return freeink::content::parseLcpLicense(reinterpret_cast<const char*>(json), len, license);
    },
    [](const void* block, uint32_t field) {
      const auto& license = *static_cast<const LcpLicense*>(block);
      return text(field == 0 ? license.provider : license.hint);
    },
    [](void* block) { std::destroy_at(static_cast<LcpLicense*>(block)); },
    [](const uint8_t* pass, size_t len, uint8_t* out) {
      freeink::content::WolfsslCrypto crypto;
      freeink::content::lcpUserKey(crypto, reinterpret_cast<const char*>(pass), len, out);
    },
    [](uint8_t* keys) -> size_t {
      if constexpr (sizeof(RELEASE_KEY) == 1) return 0;
      freeink::content::WolfsslCrypto crypto;
      return crypto.x25519MakeKey(keys, keys + 32);
    },
    [](const uint8_t* bytes, size_t len, uint8_t* out, size_t capacity) -> size_t {
      if constexpr (sizeof(RELEASE_KEY) == 1) return 0;
      const String encoded = base64::encode(bytes, len);
      const size_t n = std::min<size_t>(encoded.length(), capacity);
      memcpy(out, encoded.c_str(), n);
      return n;
    },
    [](const uint8_t* in, size_t len, uint8_t* out, size_t capacity) {
      return freeink::content::base64Decode(reinterpret_cast<const char*>(in), len, out, capacity);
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
    [](uint32_t event, const char* a, const char* b, int32_t n) {
      switch (event) {
        case 5:
          LOG_ERR("OPDS", "LCP license fetch failed (status %d)", static_cast<int>(n));
          break;
        case 6:
          LOG_DBG("OPDS", "LCP fulfill: %s -> %s", a, b);
          break;
        case 7:
          LOG_ERR("OPDS", "LCP unlock failed (status %d)", static_cast<int>(n));
          break;
        case 12:
          LOG_ERR("LCPDEV", "Keygen failed");
          break;
        case 13:
          LOG_ERR("LCPDEV", "Enroll failed (status %d)", static_cast<int>(n));
          break;
        case 14:
          LOG_ERR("LCPDEV", "Cannot persist device identity");
          break;
        case 15:
          LOG_INF("LCPDEV", "Enrolled as %s", a);
          break;
        case 18:
          LOG_ERR("BKEY", "Wrap failed");
          break;
        default:
          break;
      }
    },
};

extern "C" bool xp_opds_open(void* slot, const char* path) {
  return Storage.openFileForRead("OPDS", path, *static_cast<HalFile*>(slot));
}

extern "C" bool xp_opds_ensure(const char* path) { return Storage.ensureDirectoryExists(path); }
extern "C" bool xp_opds_clear_directory(const char* path) { return Storage.removeDir(path); }
extern "C" const XpLibraryIo* xp_opds_library(void* storage, uint8_t** dirty) {
  return library::dirtyServices(storage, dirty);
}

extern "C" const char* xp_opds_version() {
#if defined(FREEINK_NET_WOLFSSL)
  return CROSSPOINT_VERSION;
#else
  return nullptr;
#endif
}
extern "C" bool xp_opds_cover_taken() { return takeDetailsCover(); }

extern "C" void xp_opds_truncated() { LOG_INF("OPDS", "Feed truncated to fit memory"); }
extern "C" void xp_opds_mkdir_failed(const char* folder) {
  LOG_ERR("OPDS", "mkdir failed for %s, using SD root", folder);
}
extern "C" void xp_opds_not_epub(uint32_t m) {
  LOG_ERR("OPDS", "Downloaded file is not an EPUB (magic %02x%02x%02x%02x)", static_cast<unsigned>(m >> 24),
          static_cast<unsigned>((m >> 16) & 0xff), static_cast<unsigned>((m >> 8) & 0xff),
          static_cast<unsigned>(m & 0xff));
}
extern "C" void xp_opds_downloading(const char* url, const char* path) {
  LOG_DBG("OPDS", "Downloading: %s -> %s", url, path);
}
extern "C" void xp_opds_move_failed(const char* path) { LOG_ERR("OPDS", "Failed to move download to %s", path); }
extern "C" void xp_opds_details_memory() { LOG_ERR("OPDS", "OOM: publication details"); }
extern "C" void xp_opds_cover_heap() { LOG_INF("OPDS", "Skipping cover: low heap"); }
extern "C" void xp_opds_cover_failed(int32_t code) {
  LOG_ERR("OPDS", "Cover download failed: %d", static_cast<int>(code));
}
extern "C" void xp_opds_tokens_failed(const char* url) { LOG_ERR("OPDS", "Failed to persist OPDS tokens for %s", url); }
extern "C" void xp_opds_cache_failed(const char* path) { LOG_ERR("BookCache", "Failed to clear cache: %s", path); }
extern "C" void xp_opds_cache_checked(const char* path) {
  LOG_DBG("BookCache", "Done checking metadata cache for: %s", path);
}
