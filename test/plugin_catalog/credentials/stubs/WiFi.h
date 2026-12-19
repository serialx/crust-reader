#pragma once
#include "Oracle.h"
constexpr int WIFI_OFF = 0;
struct FakeWiFi {
  void disconnect(bool) { oracle::record("wifi-disconnect"); }
  void mode(int) { oracle::record("wifi-off"); }
};
inline FakeWiFi WiFi;
