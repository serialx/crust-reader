#pragma once
#include <cstdint>
#include <string>
using String = std::string;
struct Address {
  const char* value;
  String toString() const { return value; }
};
static struct {
  unsigned getFreeHeap() { return 99237; }
  unsigned getMaxAllocHeap() { return 55555; }
} ESP;
static struct {
  int status() { return 6; }
  Address softAPIP() { return {"A"}; }
  Address localIP() { return {"B"}; }
  void BSSID(uint8_t* out) {
    for (int i = 0; i < 6; ++i) out[i] = 50 * i;
  }
  int channel() { return 7; }
  int RSSI() { return -51; }
} WiFi;
