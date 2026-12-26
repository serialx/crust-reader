#include <Arduino.h>
#include <Logging.h>
#include <WiFi.h>

extern "C" {
int32_t xp_net_status() { return WiFi.status(); }
uint32_t xp_net_largest() { return ESP.getMaxAllocHeap(); }

void xp_net_addresses(bool ap, const char* http, const char* ws) {
  const String ipAddr = ap ? WiFi.softAPIP().toString() : WiFi.localIP().toString();
#if defined(ENABLE_SERIAL_LOG) && LOG_LEVEL >= 2
  logPrintf("DBG", "WEB", http, ipAddr.c_str());
  logPrintf("DBG", "WEB", ws, ipAddr.c_str(), 81);
#endif
}
void xp_net_connected(const char* format) {
  uint8_t b[6] = {};
  WiFi.BSSID(b);
  logPrintf("DBG", "WIFI", format, unsigned(b[0]), unsigned(b[1]), unsigned(b[2]), unsigned(b[3]), unsigned(b[4]),
            unsigned(b[5]), WiFi.channel(), WiFi.RSSI());
}
void xp_mode_scroll(const char* format, int32_t delta, uint16_t count) {
  logPrintf("DBG", "LIST", format, "NetworkModeSelection", int(delta), count);
}
void xp_mode_scene_error(const char* format) { logPrintf("ERR", "RUI", format, "NetworkModeSelection"); }
}
