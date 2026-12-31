#pragma once
#include <algorithm>
#include <cassert>
#include <cstdint>
#include <cstdlib>
#include <cstring>
#define PROGMEM
uint32_t millis();
uint32_t micros();
struct HostEsp {
  const char* getChipModel() const { return "ESP32-C3"; }
  uint32_t getChipRevision() const { return 3; }
  uint32_t getFlashChipSize() const { return 16U << 20; }
  uint32_t getFreeHeap() const;
  uint32_t getMaxAllocHeap() const;
  void restart() const { std::abort(); }
};
inline HostEsp ESP;

#include <cmath>
#include <string>
struct String : std::string {
  using std::string::string;
  bool startsWith(const char*);
  String substring(int);
  void trim();
  bool concat(const char*, size_t);
};
struct SerialDevice {
  operator bool() const;
  int available();
  String readStringUntil(char);
  void printf(const char*, ...);
  size_t write(const uint8_t*, size_t);
  void begin(int);
  void setTxTimeoutMs(int);
};
extern SerialDevice Serial, logSerial;
void registerLogLoopTask();
void drainLogs();
long random(long);
constexpr int HIGH = 1, LOW = 0, OUTPUT = 1, INPUT = 0;
void digitalWrite(int, int);
void pinMode(int, int);
using gpio_num_t = int;
void gpio_hold_dis(int);
void gpio_hold_en(int);
int digitalRead(int);
void delay(int);
extern "C" void vTaskDelay(uint32_t);
using TaskHandle_t = void*;
using SemaphoreHandle_t = void*;
using QueueHandle_t = void*;
using portMUX_TYPE = int;
#define portMUX_INITIALIZER_UNLOCKED 0
#define RTC_NOINIT_ATTR
void taskENTER_CRITICAL(int*);
void taskEXIT_CRITICAL(int*);
inline uint8_t pgm_read_byte(const uint8_t* p) { return *p; }
uint32_t mz_crc32(int, const uint8_t*, size_t);
