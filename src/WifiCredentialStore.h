#pragma once
#include <xp_wifi_store.h>

#include <optional>
#include <string>
#include <string_view>

struct WifiCredential {
  std::string ssid;
  std::string password;  // Plaintext in memory; obfuscated with hardware key on disk
};

namespace wifi_store {
inline constexpr char path[] = "/.crosspoint/wifi.json";
inline XpStoreBytes bytes(std::string_view s) { return {reinterpret_cast<const uint8_t*>(s.data()), s.size()}; }
inline std::string copy(XpStoreBytes s) { return {reinterpret_cast<const char*>(s.data), s.len}; }
inline void copyRow(void* ctx, XpStoreBytes ssid, XpStoreBytes password) {
  *static_cast<WifiCredential*>(ctx) = {copy(ssid), copy(password)};
}
inline std::optional<WifiCredential> findCredential(std::string_view ssid) {
  WifiCredential row;
  if (!xp_wifi_store_find(bytes(ssid), &row, copyRow)) return std::nullopt;
  return row;
}
inline std::optional<WifiCredential> getCredentialAt(size_t index) {
  WifiCredential row;
  if (!xp_wifi_store_at(index, &row, copyRow)) return std::nullopt;
  return row;
}
inline void copyName(void* ctx, XpStoreBytes ssid, XpStoreBytes) { *static_cast<std::string*>(ctx) = copy(ssid); }
inline std::string getLastConnectedSsid() {
  std::string name;
  xp_wifi_store_last(&name, copyName);
  return name;
}
}  // namespace wifi_store
