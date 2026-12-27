#include "KOReaderSyncClient.h"

#include <HalMemory.h>
#include <KOReaderCredentialStore.h>
#include <Logging.h>
#include <SecureHttpClient.h>
#include <xp_sync_exchange.h>

#include "SyncBridge.h"

int KOReaderSyncClient::lastHttpCode = 0;

namespace {
struct Session {
  std::optional<freeink::SecureHttpClient> http;
  std::string url, body, temporary;
  size_t free = 0, block = 0;
};
static_assert(sizeof(Session) <= 144 * sizeof(uintptr_t) && alignof(Session) <= kSyncSlotAlignment);
std::string copy(XpSyncSpan s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
}  // namespace

extern "C" {
void xp_ko_open(void* slot) { new (slot) Session; }
void xp_ko_close(void* slot) { static_cast<Session*>(slot)->~Session(); }
XpKoAccount xp_ko_account() {
  return {syncSpan(KOREADER_STORE.getUsername()), syncSpan(KOREADER_STORE.getServerUrl()),
          !KOREADER_STORE.getPassword().empty(), static_cast<uint8_t>(KOREADER_STORE.getServerType())};
}
XpSyncSpan xp_ko_secret(void* raw, bool basic) {
  auto& value = static_cast<Session*>(raw)->temporary;
  value = basic ? KOREADER_STORE.getBasicAuthorization() : KOREADER_STORE.getMd5Password();
  return syncSpan(value);
}
XpKoHeader xp_ko_custom(size_t index) {
  const auto& header = KOREADER_STORE.getCustomHeaders()[index];
  return {syncSpan(header.name), syncSpan(header.value)};
}
void xp_ko_status(int code) { KOReaderSyncClient::lastHttpCode = code; }
void xp_ko_url(void* raw, XpSyncSpan s) {
  static_cast<Session*>(raw)->url.append(reinterpret_cast<const char*>(s.data), s.len);
}
void xp_ko_body(void* raw, XpSyncSpan s) {
  static_cast<Session*>(raw)->body.append(reinterpret_cast<const char*>(s.data), s.len);
}
XpKoHeap xp_ko_heap(void* raw) {
  auto& c = *static_cast<Session*>(raw);
  const auto h = HalMemory::getDefaultHeap();
  c.free = h.freeBytes;
  c.block = h.largestBlockBytes;
  return {c.free, c.block};
}
bool xp_ko_begin(void* raw) {
  auto& c = *static_cast<Session*>(raw);
  c.http.emplace().setInsecure();
  return c.http->begin(c.url);
}
void xp_ko_header(void* raw, XpSyncSpan key, XpSyncSpan value) {
  auto& c = *static_cast<Session*>(raw);
  c.http->addHeader(copy(key), copy(value));
  std::string{}.swap(c.temporary);
}
int xp_ko_get(void* raw) { return static_cast<Session*>(raw)->http->GET(); }
int xp_ko_send(void* raw, const char* method) {
  auto& c = *static_cast<Session*>(raw);
  return c.http->sendRequest(method, c.body);
}
XpSyncSpan xp_ko_response(void* raw) { return syncSpan(static_cast<Session*>(raw)->http->getString()); }
void xp_ko_end(void* raw) { static_cast<Session*>(raw)->http->end(); }
}
extern "C" void xp_ko_log(void* raw, uint32_t event, int32_t value, const XpKoOutput* out) {
  const auto& c = *static_cast<Session*>(raw);
  switch (static_cast<XpSyncHttpDiagnostic>(event)) {
    case XP_SYNC_HTTP_DIAG_UNUSED:
      break;
    case XP_SYNC_HTTP_DIAG_NO_CREDENTIALS:
      LOG_DBG("KOSync", "No credentials configured");
      break;
    case XP_SYNC_HTTP_DIAG_AUTH:
      LOG_DBG("KOSync", "Authenticating (heap: %u)", (unsigned)ESP.getFreeHeap());
      break;
    case XP_SYNC_HTTP_DIAG_CREATE:
      LOG_DBG("KOSync", "Creating account (heap: %u)", (unsigned)ESP.getFreeHeap());
      break;
    case XP_SYNC_HTTP_DIAG_GET:
      LOG_DBG("KOSync", "Getting progress (heap: %u)", (unsigned)ESP.getFreeHeap());
      break;
    case XP_SYNC_HTTP_DIAG_UPDATE:
      LOG_DBG("KOSync", "Updating progress (heap: %u)", (unsigned)ESP.getFreeHeap());
      break;
    case XP_SYNC_HTTP_DIAG_LOW_HEAP:
      LOG_ERR("KOSync",
              "Insufficient allocatable heap for TLS handshake: %zu bytes free (need %u), %zu max alloc (need %u)",
              c.free, 35000u, c.block, 20000u);
      break;
    case XP_SYNC_HTTP_DIAG_BAD_URL:
      LOG_ERR("KOSync", "Bad URL");
      break;
    case XP_SYNC_HTTP_DIAG_AUTH_RESPONSE:
      LOG_DBG("KOSync", "Auth response: %d", value);
      break;
    case XP_SYNC_HTTP_DIAG_CREATE_RESPONSE:
      LOG_DBG("KOSync", "Create user response: %d", value);
      break;
    case XP_SYNC_HTTP_DIAG_GET_RESPONSE:
      LOG_DBG("KOSync", "Get progress response: %d", value);
      break;
    case XP_SYNC_HTTP_DIAG_JSON_ERROR: {
      constexpr const char* names[] = {"Ok", "EmptyInput", "IncompleteInput", "InvalidInput", "NoMemory", "TooDeep"};
      LOG_ERR("KOSync", "JSON parse failed: %s", names[value]);
      break;
    }
    case XP_SYNC_HTTP_DIAG_RICH_POSITION:
      LOG_DBG("KOSync", "Got rich position: spine=%u page=%u/%u para=%u", out->rich.spine, out->rich.page,
              out->rich.pages, static_cast<unsigned>(value));
      break;
    case XP_SYNC_HTTP_DIAG_PROGRESS:
      LOG_DBG("KOSync", "Got progress: %.2f%%", out->percentage * 100);
      break;
    case XP_SYNC_HTTP_DIAG_REQUEST_BODY:
      LOG_DBG("KOSync", "Request body prepared");
      break;
    case XP_SYNC_HTTP_DIAG_UPDATE_RESPONSE:
      LOG_DBG("KOSync", "Update progress response: %d", value);
      break;
  }
}

KOReaderSyncClient::Error KOReaderSyncClient::authenticate() { return static_cast<Error>(xp_ko_login(false)); }
KOReaderSyncClient::Error KOReaderSyncClient::createUser() { return static_cast<Error>(xp_ko_login(true)); }
#ifdef XP_APP_TEST
#include "../../test/sync_golden/ProgressAdapter.inc"
KOReaderSyncClient::Error KOReaderSyncClient::getProgress(const std::string& document, KOReaderProgress& out) {
  return static_cast<Error>(xp_ko_test_progress(&document, &out, false, nullptr));
}
KOReaderSyncClient::Error KOReaderSyncClient::updateProgress(const KOReaderProgress& progress) {
  return static_cast<Error>(xp_ko_test_progress(nullptr, const_cast<KOReaderProgress*>(&progress), true, nullptr));
}
#endif
const char* KOReaderSyncClient::errorString(Error error) { return xp_sync_error_string(error); }
