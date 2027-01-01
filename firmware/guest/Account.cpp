// The application's account owner keeps the strings until the next edit.
// The network service consumes each view during a synchronous operation.
#include <KOReaderCredentialStore.h>
#include <KOReaderSyncClient.h>
#include <SyncBridge.h>
#include <xp_sync_exchange.h>

int KOReaderSyncClient::lastHttpCode = 0;
extern "C" {
XpKoAccount xp_ko_account() {
  return {syncSpan(KOREADER_STORE.getUsername()), syncSpan(KOREADER_STORE.getServerUrl()),
          !KOREADER_STORE.getPassword().empty(), static_cast<uint8_t>(KOREADER_STORE.getServerType())};
}
void xp_ko_status(int code) { KOReaderSyncClient::lastHttpCode = code; }
XpSyncAccount xp_extension_account() {
  return {syncSpan(KOREADER_STORE.getUsername()), syncSpan(KOREADER_STORE.getServerUrl()),
          KOREADER_STORE.hasCredentials(), KOREADER_STORE.getServerType() == KOReaderServerType::KOSYNC};
}
XpSyncSpan board_ko_password() { return syncSpan(KOREADER_STORE.getPassword()); }
void board_ko_digest(char* out) {
  const auto password = board_ko_password();
  board_md5_hex(password.data, password.len, out);
}
size_t xp_clip_headers() { return KOREADER_STORE.getCustomHeaders().size(); }
XpKoHeader xp_ko_custom(size_t index) {
  const auto& header = KOREADER_STORE.getCustomHeaders()[index];
  return {syncSpan(header.name), syncSpan(header.value)};
}
XpSyncSpan xp_extension_custom(size_t index, bool value) {
  const auto header = xp_ko_custom(index);
  return value ? header.value : header.name;
}
}
