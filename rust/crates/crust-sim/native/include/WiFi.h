#pragma once
struct WifiObj {
  void setSleep(bool);
  int status();
  void disconnect(bool, bool = false);
  void mode(int);
  int16_t scanNetworks();
  String SSID(int);
  int RSSI(int);
  void scanDelete();
  void persistent(bool);
  void setScanMethod(int);
  void setSortMethod(int);
  void begin(const char*, const char*);
  int getMode();
  void onEvent(void (*)(int, int), int);
};
extern WifiObj WiFi;
enum {
  WL_CONNECTED = 3,
  WIFI_STA,
  WIFI_ALL_CHANNEL_SCAN,
  WIFI_CONNECT_AP_BY_SIGNAL,
  WIFI_MODE_NULL,
  WIFI_OFF,
  ARDUINO_EVENT_WIFI_STA_START,
  ARDUINO_EVENT_WIFI_AP_START
};
using WiFiEvent_t = int;
using esp_err_t = int;
void esp_restart();
int esp_wifi_set_max_tx_power(int);
using arduino_event_id_t = int;
using arduino_event_info_t = int;
constexpr int ESP_OK = 0;
