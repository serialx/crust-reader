#pragma once
struct HardwareSerial {
  void begin(unsigned long) {}
  operator bool() const { return true; }
};
static HardwareSerial Serial;
struct Print {
  virtual size_t write(uint8_t) = 0;
  virtual size_t write(const uint8_t*, size_t) = 0;
  virtual void flush() = 0;
};
