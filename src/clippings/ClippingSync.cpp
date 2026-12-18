#include "ClippingSync.h"

#include <BuildScratch.h>
#include <HalMemory.h>
#include <KOReaderCredentialStore.h>
#include <Logging.h>
#include <Memory.h>
#include <SecureHttpClient.h>
#include <strings.h>
#include <xp_clippings.h>

#include <cstring>
#include <optional>

namespace {
// One item per response: 4 KiB text may occupy 24 KiB when JSON-escaped.
// Requests and responses share one buffer.
constexpr size_t BUFFER_SIZE = 32 * 1024;

XpAppText span(const char* bytes, size_t size) { return {reinterpret_cast<const uint8_t*>(bytes), size}; }

bool request(freeink::SecureHttpClient& http, const std::string& url, char* buffer, size_t& received,
             size_t payloadSize = 0) {
  const bool upload = payloadSize != 0;
  if (!http.begin(url)) {
    LOG_ERR("CLIP", "Invalid sync URL");
    return false;
  }
  // addHeader() appends, so a configured Authorization header replaces Basic auth instead of duplicating it.
  bool customAuthorization = false;
  for (const auto& header : KOREADER_STORE.getCustomHeaders()) {
    if (header.name.empty()) continue;
    http.addHeader(header.name, header.value);
    if (strcasecmp(header.name.c_str(), "Authorization") == 0) customAuthorization = true;
  }
  http.addHeader("x-auth-user", KOREADER_STORE.getUsername());
  http.addHeader("x-auth-key", KOREADER_STORE.getMd5Password());
  if (!customAuthorization) http.addHeader("Authorization", KOREADER_STORE.getBasicAuthorization());
  http.addHeader("Content-Type", "application/json");
  received = 0;
  const int status = http.sendRequest(upload ? "PUT" : "GET", reinterpret_cast<const uint8_t*>(buffer), payloadSize,
                                      [&](const uint8_t* data, const size_t length) {
                                        if (length >= BUFFER_SIZE - received) return false;
                                        memcpy(buffer + received, data, length);
                                        received += length;
                                        return true;
                                      });
  if (status != 200 || !http.responseComplete()) {
    LOG_ERR("CLIP", "Clipping sync HTTP %d (complete=%d)", status, http.responseComplete());
    return false;
  }
  buffer[received] = '\0';
  return true;
}
}  // namespace

namespace {
struct Resources {
#if defined(CONFIG_IDF_TARGET_ESP32C3) && CONFIG_IDF_TARGET_ESP32C3
  static constexpr auto releaseScratch = [](char* bytes) { buildscratch::release(reinterpret_cast<uint8_t*>(bytes)); };
  const bool ownScratch = buildscratch::preferOwned();
  decltype(makeUniqueNoThrow<char[]>(BUFFER_SIZE)) owned =
      ownScratch ? makeUniqueNoThrow<char[]>(BUFFER_SIZE) : nullptr;
  std::unique_ptr<char[], decltype(releaseScratch)> loan{
      ownScratch ? nullptr : reinterpret_cast<char*>(buildscratch::claim(BUFFER_SIZE)), releaseScratch};
  char* buffer = owned ? owned.get() : loan.get();
#else
  decltype(makeUniqueNoThrow<char[]>(BUFFER_SIZE)) owned = makeUniqueNoThrow<char[]>(BUFFER_SIZE);
  char* buffer = owned.get();
#endif
  std::unique_ptr<freeink::SecureHttpClient> http = makeUniqueNoThrow<freeink::SecureHttpClient>();
  std::string url;
  std::string text;

  XpAppText send(const std::string& target, size_t size = 0) {
    size_t received = 0;
    if (!request(*http, target, buffer, received, size)) return {};
    return span(buffer, received);
  }
};

// Rust opens these resources after loading the book and releases them before unloading it.
struct Transport {
  const std::string& hash;
  std::optional<Resources> resources;
};

Resources& resources(void* ctx) { return *static_cast<Transport*>(ctx)->resources; }

constexpr XpClippingTransport transport{
    .open = [](void* ctx, XpAppText* server) -> uint8_t* {
      auto& t = *static_cast<Transport*>(ctx);
      auto& r = t.resources.emplace();
      auto heap = HalMemory::getDefaultHeap();
      if (!r.buffer || !r.http || heap.freeBytes < 40000 || heap.largestBlockBytes < 20000) {
        LOG_ERR("CLIP", "Insufficient heap for clipping sync");
        return nullptr;
      }
      r.http->setInsecure();
      const auto& url = KOREADER_STORE.getServerUrl();
      *server = span(url.data(), url.size());
      return reinterpret_cast<uint8_t*>(r.buffer);
    },
    .probe =
        [](void* ctx, XpAppText base, bool prefixHttp) {
          auto& r = resources(ctx);
          std::string url = prefixHttp ? "http://" : "";
          url.append(reinterpret_cast<const char*>(base.data), base.len);
          r.url = std::move(url) + "/api/v1/clippings/" + static_cast<Transport*>(ctx)->hash;
          return r.send(r.url + "?cursor=0&limit=1&format=reader");
        },
    .text =
        [](void* ctx, size_t length) {
          auto& text = resources(ctx).text;
          text.resize(length);
          return reinterpret_cast<uint8_t*>(text.data());
        },
    .put =
        [](void* ctx, size_t size) {
          auto& r = resources(ctx);
          return r.send(r.url, size);
        },
    .page =
        [](void* ctx, uint64_t cursor) {
          auto& r = resources(ctx);
          return r.send(r.url + "?limit=1&format=reader&cursor=" + std::to_string(cursor));
        },
    .incompatible = [] { LOG_ERR("CLIP", "Clipping sync requires a compatible crosspoint-sync server"); },
    .close = [](void* ctx) { static_cast<Transport*>(ctx)->resources.reset(); },
};
}  // namespace

bool clippingSync::run(const std::string& bookPath, const std::string& documentHash) {
  if (!KOREADER_STORE.getSyncClippings()) return true;
  if (!KOREADER_STORE.hasCredentials()) return false;
  Transport context{documentHash, {}};
  return xp_sync_clippings(span(bookPath.data(), bookPath.size()), &context, &transport);
}

// Reader owns the transaction. Its stack slot holds the transport through close.
extern "C" const XpClippingTransport* xp_reader_clipping_open(void* slot, const void* hash) {
  static_assert(sizeof(Transport) <= 32 * sizeof(void*) && alignof(Transport) <= alignof(void*));
  new (slot) Transport{*static_cast<const std::string*>(hash), {}};
  return &transport;
}
extern "C" void xp_reader_clipping_close(void* slot) { static_cast<Transport*>(slot)->~Transport(); }
