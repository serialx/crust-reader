#include "SyncRequest.h"

#include <HalMemory.h>
#include <KOReaderCredentialStore.h>
#include <Memory.h>
#include <SecureHttpClient.h>
#include <SyncBridge.h>
#include <xp_sync_exchange.h>

#include <cstring>

namespace {
using ExtensionClient = freeink::SecureHttpClient;
std::string copy(XpSyncSpan bytes) { return {reinterpret_cast<const char*>(bytes.data), bytes.len}; }
}  // namespace

std::string SyncRequest::account() { return KOREADER_STORE.getUsername() + "@" + KOREADER_STORE.getBaseUrl(); }

extern "C" {
XpSyncAccount xp_extension_account() {
  return XpSyncAccount{syncSpan(KOREADER_STORE.getUsername()), syncSpan(KOREADER_STORE.getServerUrl()),
                       KOREADER_STORE.hasCredentials(), KOREADER_STORE.getServerType() == KOReaderServerType::KOSYNC};
}
void* xp_extension_open() {
  auto client = makeUniqueNoThrow<ExtensionClient>();
  if (client) client->setInsecure();
  return client.release();
}
void xp_extension_close(void* p) { delete static_cast<ExtensionClient*>(p); }
void xp_extension_heap(size_t* available, size_t* largest) {
  const auto heap = HalMemory::getDefaultHeap();
  *available = heap.freeBytes;
  *largest = heap.largestBlockBytes;
}
bool xp_extension_begin(void* p, XpSyncSpan url) { return static_cast<ExtensionClient*>(p)->begin(copy(url)); }
XpSyncSpan xp_extension_custom(size_t index, bool value) {
  const auto& h = KOREADER_STORE.getCustomHeaders()[index];
  return syncSpan(value ? h.value : h.name);
}
void xp_extension_header(void* p, XpSyncSpan key, XpSyncSpan value) {
  static_cast<ExtensionClient*>(p)->addHeader(copy(key), copy(value));
}
void xp_extension_credential(void* p, XpSyncSpan key, bool basic) {
  static_cast<ExtensionClient*>(p)->addHeader(
      copy(key), basic ? KOREADER_STORE.getBasicAuthorization() : KOREADER_STORE.getMd5Password());
}
XpSyncReply xp_extension_send(void* p, const char* method, uint8_t* buffer, size_t length, size_t capacity) {
  auto& http = *static_cast<ExtensionClient*>(p);
  XpSyncReply reply{};
  reply.status = http.sendRequest(method, buffer, length, [&](const uint8_t* data, size_t n) {
    if (n >= capacity - reply.received) {
      reply.overflow = true;
      return false;
    }
    memcpy(buffer + reply.received, data, n);
    reply.received += n;
    return true;
  });
  reply.complete = http.responseComplete();
  return reply;
}
}
