#pragma once
#include <cstdint>
#include <cstring>
enum { ESP_MAC_WIFI_STA };
inline void esp_read_mac(uint8_t* out, int) {
  // Stock X3 emulator network interface.
  constexpr uint8_t mac[]{0x52, 0x54, 0x00, 0x12, 0x34, 0x56};
  std::memcpy(out, mac, sizeof(mac));
}
