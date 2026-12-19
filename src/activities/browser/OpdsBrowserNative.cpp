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

#include "activities/util/DetailsActivity.h"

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

// The temporary cover the X3 details page may adopt. DetailsActivity keeps a
// pointer to it, so it outlives the page.
std::string detailCover;

XpOpdsText text(const std::string& s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
std::string owned(XpAppText t) { return std::string(reinterpret_cast<const char*>(t.data), t.len); }
}  // namespace

const XpOpdsBrowser XP_OPDS_BROWSER{
    [](const char* path) { return Storage.exists(path); },
    [](const char* path) { return Storage.mkdir(path); },
    [](const char* path) { return static_cast<bool>(Storage.ensureDirectoryExists(path)); },
    [](const char* path) { return Storage.remove(path); },
    [](const char* path) { return Storage.removeDir(path); },
    [](const char* from, const char* to) { return Storage.replaceFile(from, to); },
    [](const char* path, uint8_t* magic) {
      HalFile check;
      if (Storage.openFileForRead("OPDS", path, check)) {
        check.read(magic, 4);
      }
      if (check.isOpen()) check.close();
    },
    library::dirtyServices,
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
#if defined(FREEINK_NET_WOLFSSL)
    CROSSPOINT_VERSION,
#else
    nullptr,
#endif
    [] {
      const bool taken = detailCover.empty();
      std::string().swap(detailCover);
      return taken;
    },
    [](uint32_t event, const char* a, const char* b, int32_t n) {
      switch (event) {
        case 0:
          LOG_INF("OPDS", "Feed truncated to fit memory");
          break;
        case 1:
          LOG_ERR("OPDS", "mkdir failed for %s, using SD root", a);
          break;
        case 2: {
          const auto m = static_cast<uint32_t>(n);
          LOG_ERR("OPDS", "Downloaded file is not an EPUB (magic %02x%02x%02x%02x)", static_cast<unsigned>(m >> 24),
                  static_cast<unsigned>((m >> 16) & 0xff), static_cast<unsigned>((m >> 8) & 0xff),
                  static_cast<unsigned>(m & 0xff));
          break;
        }
        case 3:
          LOG_DBG("OPDS", "Downloading: %s -> %s", a, b);
          break;
        case 4:
          LOG_ERR("OPDS", "Failed to move download to %s", a);
          break;
        case 5:
          LOG_ERR("OPDS", "LCP license fetch failed (status %d)", static_cast<int>(n));
          break;
        case 6:
          LOG_DBG("OPDS", "LCP fulfill: %s -> %s", a, b);
          break;
        case 7:
          LOG_ERR("OPDS", "LCP unlock failed (status %d)", static_cast<int>(n));
          break;
        case 8:
          LOG_ERR("OPDS", "OOM: publication details");
          break;
        case 9:
          LOG_INF("OPDS", "Skipping cover: low heap");
          break;
        case 10:
          LOG_ERR("OPDS", "Cover download failed: %d", static_cast<int>(n));
          break;
        case 11:
          LOG_ERR("OPDS", "Failed to persist OPDS tokens for %s", a);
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
        case 16:
          LOG_ERR("BookCache", "Failed to clear cache: %s", a);
          break;
        case 17:
          LOG_DBG("BookCache", "Done checking metadata cache for: %s", a);
          break;
        case 18:
          LOG_ERR("BKEY", "Wrap failed");
          break;
        default:
          break;
      }
    },
};

std::unique_ptr<Activity> createOpdsDetails(GfxRenderer& renderer, MappedInputManager& input,
                                            const XpOpdsDetailsLaunch& launch) {
  DetailsSpec spec;
  spec.header = owned(launch.header);
  spec.title = owned(launch.title);
  spec.author = owned(launch.author);
  spec.metadata = owned(launch.metadata);
  spec.showCover = true;
  spec.coverPath = owned(launch.cover);
  spec.status = owned(launch.status);
  spec.copies = owned(launch.copies);
  spec.holds = owned(launch.holds);
  spec.descriptionHeading = owned(launch.heading);
  spec.description = owned(launch.description);
  spec.descriptionHtml = true;
  spec.actionLabel = owned(launch.action);
  std::string cover = spec.coverPath;
  auto details = makeUniqueNoThrow<DetailsActivity>(renderer, input, std::move(spec));
  if (!details) return nullptr;
  detailCover = std::move(cover);
#if FREEINK_DRIVER_UC8253_X3 && CONFIG_IDF_TARGET_ESP32C3
  if (!detailCover.empty()) details->useTemporaryCover(detailCover);
#endif
  return details;
}
