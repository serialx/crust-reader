constexpr auto options = [](float pct) {
  return XpKoOptions{pct,
                     static_cast<uint8_t>(KOREADER_STORE.getSyncBehavior() == KOReaderSyncBehavior::SMART),
                     KOREADER_STORE.getSyncClippings(),
                     KOREADER_STORE.supportsRichProgress(),
                     KOREADER_STORE.getSendMetadata(),
                     KOREADER_STORE.supportsExtendedMetadata(),
                     0,
                     {0, 0}};
};
constexpr auto filename = [] { return KOREADER_STORE.getMatchMethod() == DocumentMatchMethod::FILENAME; };
void boot() { ko::load(); }
constexpr auto present = []() -> uint8_t { return KOREADER_STORE.hasCredentials(); };
bool xp_reader_sleep_enabled() { return KOREADER_STORE.getSyncOnSleep(); }
std::string copy(XpSyncSpan s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
XpSyncSpan xp_ko_secret(void* raw, bool basic) {
  auto& value = static_cast<Session*>(raw)->temporary;
  value = basic ? KOREADER_STORE.getBasicAuthorization() : KOREADER_STORE.getMd5Password();
  return syncSpan(value);
}
void xp_ko_header(void* raw, XpSyncSpan key, XpSyncSpan value) {
  auto& c = *static_cast<Session*>(raw);
  c.http->addHeader(copy(key), copy(value));
  std::string{}.swap(c.temporary);
}
