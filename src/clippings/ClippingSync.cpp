#include "ClippingSync.h"

#include <BuildScratch.h>
#include <HalMemory.h>
#include <KOReaderCredentialStore.h>
#include <Logging.h>
#include <Memory.h>
#include <SecureHttpClient.h>
#include <xp_clippings.h>

#include <cstring>
#include <optional>

namespace {
// One item per response: 4 KiB text may occupy 24 KiB when JSON-escaped.
// Requests and responses share one buffer.
constexpr size_t BUFFER_SIZE = 32 * 1024;

XpAppText span(const char* bytes, size_t size) { return {reinterpret_cast<const uint8_t*>(bytes), size}; }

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
};
struct Slot {
  XpClippingTransport document;
  std::optional<Resources> resources;
};
}  // namespace

extern "C" uint8_t* xp_clip_open(Slot* slot, XpAppText* server) {
  auto& r = slot->resources.emplace();
  auto heap = HalMemory::getDefaultHeap();
  if (!r.buffer || !r.http || heap.freeBytes < 40000 || heap.largestBlockBytes < 20000) {
    LOG_ERR("CLIP", "Insufficient heap for clipping sync");
    return nullptr;
  }
  r.http->setInsecure();
  const auto& url = KOREADER_STORE.getServerUrl();
  *server = span(url.data(), url.size());
  return reinterpret_cast<uint8_t*>(r.buffer);
}
extern "C" void xp_clip_close(Slot* slot) { slot->resources.reset(); }

extern "C" void xp_clip_url(Slot* slot, const XpAppText* parts, size_t count) {
  auto& url = slot->resources->url;
  for (size_t i = 0; i < count; ++i) url.append(reinterpret_cast<const char*>(parts[i].data), parts[i].len);
}

extern "C" bool xp_clip_begin(Slot* slot, XpAppText suffix) {
  auto& r = *slot->resources;
  if (suffix.len == 0) return r.http->begin(r.url);
  auto target = r.url;
  target.append(reinterpret_cast<const char*>(suffix.data), suffix.len);
  return r.http->begin(target);
}

// Credential strings are consumed here. The caller sees only header names.
extern "C" size_t xp_clip_headers() { return KOREADER_STORE.getCustomHeaders().size(); }
extern "C" XpAppText xp_clip_custom(Slot* slot, size_t index) {
  const auto& header = KOREADER_STORE.getCustomHeaders()[index];
  if (!header.name.empty()) slot->resources->http->addHeader(header.name, header.value);
  return span(header.name.data(), header.name.size());
}
extern "C" void xp_clip_auth(Slot* slot, bool basic) {
  auto& http = *slot->resources->http;
  http.addHeader("x-auth-user", KOREADER_STORE.getUsername());
  http.addHeader("x-auth-key", KOREADER_STORE.getMd5Password());
  if (basic) http.addHeader("Authorization", KOREADER_STORE.getBasicAuthorization());
  http.addHeader("Content-Type", "application/json");
}

extern "C" int xp_clip_send(Slot* slot, const char* method, size_t payload, size_t* received, bool* complete) {
  auto& r = *slot->resources;
  const int status = r.http->sendRequest(method, reinterpret_cast<const uint8_t*>(r.buffer), payload,
                                         [&](const uint8_t* data, size_t length) {
                                           if (length >= BUFFER_SIZE - *received) return false;
                                           memcpy(r.buffer + *received, data, length);
                                           *received += length;
                                           return true;
                                         });
  *complete = r.http->responseComplete();
  return status;
}
extern "C" void xp_clip_log(const char* message, int status, bool complete) {
  if (message) {
    LOG_ERR("CLIP", "%s", message);
  } else {
    LOG_ERR("CLIP", "Clipping sync HTTP %d (complete=%d)", status, complete);
  }
}

bool clippingSync::run(const std::string& bookPath, const std::string& hash) {
  if (!KOREADER_STORE.getSyncClippings()) return true;
  if (!KOREADER_STORE.hasCredentials()) return false;
  Slot slot{{span(hash.data(), hash.size())}, {}};
  return xp_sync_clippings(span(bookPath.data(), bookPath.size()), &slot, &slot.document);
}

extern "C" const XpClippingTransport* xp_reader_clipping_open(void* slot, const void* hash) {
  static_assert(sizeof(Slot) <= 32 * sizeof(void*) && alignof(Slot) <= alignof(void*));
  const auto& value = *static_cast<const std::string*>(hash);
  return &(new (slot) Slot{{span(value.data(), value.size())}, {}})->document;
}
extern "C" void xp_reader_clipping_close(void* slot) { static_cast<Slot*>(slot)->~Slot(); }
