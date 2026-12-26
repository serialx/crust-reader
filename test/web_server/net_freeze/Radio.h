#pragma once
#include "src/util/HomeButtonInput.h"

struct IPAddress {
  uint8_t bytes[4];
  operator uint32_t() const {
    uint32_t address;
    std::memcpy(&address, bytes, sizeof(address));
    return address;
  }
};
enum { WIFI_STA = 1, WIFI_ALL_CHANNEL_SCAN, WIFI_CONNECT_AP_BY_SIGNAL, ESP_MAC_WIFI_STA, ESP_OK = 0 };
using esp_err_t = int;
static bool refuseMac;
static int esp_read_mac(uint8_t* out, int type) {
  assert(type == ESP_MAC_WIFI_STA);
  event("read-mac=", !refuseMac);
  const uint8_t sample[] = {0, 1, 0xa, 0xa1, 0xfe, 0xff};
  if (!refuseMac) std::copy_n(sample, 6, out);
  return refuseMac ? -1 : ESP_OK;
}
#define LOG_ERR(tag, format, code) event("log=", code)
static void delay(int ms) { event("delay=", ms); }
static int uiOracleWifiConnectionStatus(int code) {
  event("override=", code);
  return 73;
}
struct Radio {
  IPAddress station{}, ap{};
  IPAddress localIP() {
    event("local");
    return station;
  }
  IPAddress softAPIP() {
    event("ap");
    return ap;
  }
  void persistent(bool value) { event("persistent=", value); }
  void mode(int value) { event("mode=", value); }
  void disconnect(bool off, bool erase) { event("disconnect=", off, ",", erase); }
  void setScanMethod(int method) { event("scan=", method); }
  void setSortMethod(int method) { event("sort=", method); }
  void setHostname(const char* name) {
    assert(std::string_view(name) == "CrossPoint-Reader-00010AA1FEFF");
    event("hostname");
  }
  void begin(const char*) { event("begin-open"); }
  void begin(const char*, const char*) { event("begin-protected"); }
  int status() {
    event("status=3");
    return 3;
  }
} WiFi;

struct MappedInputManager {
  enum class Button { Back };
  int mask;
  bool isPressed(Button) {
    event("held=", (mask & 1));
    return mask & 1;
  }
  bool wasPressed(Button, HomeButtonAction action) {
    event("pressed(", int(action), ")=", ((mask >> 1) & 1));
    return mask & 2;
  }
  bool wasHomeGesture(HomeButtonAction action) {
    event("home(", int(action), ")=", ((mask >> 2) & 1));
    return mask & 4;
  }
} mappedInputManager;
