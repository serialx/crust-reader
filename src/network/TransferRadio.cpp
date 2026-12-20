// Loop-task Wi-Fi, captive DNS and mDNS operations. Ownership stays with
// the transfer session, including the lifetime of the captive DNS service.
#include <BoardConfig.h>
#include <DNSServer.h>
#include <ESPmDNS.h>
#include <Logging.h>
#include <WiFi.h>

#include "SdCardFontSystem.h"

namespace {
constexpr char hotspot[] = "CrossPoint-Reader";
}
extern "C" {
void xp_web_sta() { WiFi.mode(WIFI_STA); }
void xp_web_ap() { WiFi.mode(WIFI_AP); }
void xp_web_off() { WiFi.mode(WIFI_OFF); }
bool xp_web_ap_begin() { return WiFi.softAP(hotspot, nullptr, 1, false, 4); }
void xp_web_ap_end() { WiFi.softAPdisconnect(true); }
void xp_web_ssid(bool ap, uint8_t* out) {
  if (ap)
    memcpy(out, hotspot, sizeof(hotspot));
  else
    WiFi.SSID().toCharArray(reinterpret_cast<char*>(out), 33);
}
void xp_web_mdns_end() { MDNS.end(); }
void xp_web_mdns_start() {
  if (!MDNS.begin("crosspoint")) LOG_DBG("WEBACT", "mDNS failed to start");
}
void* xp_web_dns_start() {
  auto* server = new (std::nothrow) DNSServer();
  if (server) {
    server->setErrorReplyCode(DNSReplyCode::NoError);
    server->start(53, "*", WiFi.softAPIP());
  }
  return server;
}
void xp_web_dns_next(void* server) { static_cast<DNSServer*>(server)->processNextRequest(); }
void xp_web_dns_stop(void* server) {
  auto* dns = static_cast<DNSServer*>(server);
  dns->stop();
  delete dns;
}
bool xp_web_usb_supported() { return FREEINK_CAP_USB_MSC; }
void xp_web_font_released() { sdFontSystem.uiFontBound("", true, false); }
void xp_web_activity_log(const char* message, uint32_t value) {
  LOG_DBG("WEBACT", "%s (%ld), free heap %u", message, static_cast<long>(value), ESP.getFreeHeap());
}
}
