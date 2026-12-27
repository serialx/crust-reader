#include <initializer_list>

// BoardConfig.h uses initializer_list without including it.
#include <Arduino.h>
#include <BatteryMonitor.h>
#include <BoardConfig.h>
#include <Wire.h>
#include <esp32-hal-i2c.h>

#include <cassert>
#include <cstdio>

struct HalGPIO {
  bool deviceIsX3() const { return true; }
  bool isUsbConnected() const;
} gpio;
struct {
  uint16_t getBatteryPercentage() const { return BatteryMonitor().readPercentage(); }
} powerManager;
struct {
  bool clockShowInHeader = false;
  int clockFormat = 0;
} SETTINGS;
struct {
  bool isAvailable() const { return false; }
  void formatTime(char*, size_t, bool) const {}
} halClock;
struct HeaderSample {
  uint16_t percentage;
  bool charging;
  char clock[10];
};

#include "readers.inc"

namespace {
constexpr uint8_t CURRENT = 0x0c;
constexpr uint8_t SOC = 0x2c;
int16_t milliamps;
bool pollPending;
unsigned emptyReads, privateCurrent, privateSoc;

uint16_t sample(uint8_t reg) {
  assert(reg == SOC || reg == CURRENT);
  return reg == SOC ? 41 : static_cast<uint16_t>(milliamps);
}

void pollAfterLowByte(uint8_t reg) {
  if (!pollPending || reg != CURRENT) return;
  pollPending = false;
  assert(gpio.isUsbConnected() == (milliamps > 0));
}
}  // namespace

uint8_t TwoWire::requestFrom(uint8_t address, uint8_t length, uint8_t stop) {
  assert(address == 0x55 && length == 2 && stop);
  const auto value = sample(reg);
  bytes[0] = value;
  bytes[1] = value >> 8;
  index = 0;
  return length;
}

int TwoWire::read() {
  if (index == 2) {
    ++emptyReads;
    return -1;
  }
  const auto value = bytes[index++];
  if (index == 1) pollAfterLowByte(reg);
  return value;
}

int i2cWriteReadNonStop(uint8_t bus, uint16_t address, const uint8_t* command, size_t written, uint8_t* bytes,
                        size_t length, uint32_t timeout, size_t* received) {
  assert(bus == 0 && address == 0x55 && written == 1 && length == 2 && timeout == 50);
  const auto value = sample(*command);
  if (*command == CURRENT) {
    ++privateCurrent;
  } else {
    ++privateSoc;
  }
  // Each transaction keeps its reply even if the poll runs before the caller consumes it.
  bytes[0] = value;
  bytes[1] = value >> 8;
  pollAfterLowByte(*command);
  *received = length;
  return ESP_OK;
}

int main() {
  BoardConfig::ACTIVE = BoardConfig::XTEINK_X3;
  bool passed = true;
  for (int current : {80, 0, -80}) {
    milliamps = current;
    for (bool overlap : {false, true}) {
      emptyReads = privateCurrent = privateSoc = 0;
      pollPending = overlap;
      HeaderSample header{};
      xp_native_list_status(&header);
      assert(!pollPending);
      pollPending = overlap;
      const bool usb = gpio.isUsbConnected();
      assert(!pollPending);
      std::printf("%d mA overlap=%d percent=%u header=%d usb=%d empty=%u private=%u soc=%u\n", current, overlap,
                  header.percentage, header.charging, usb, emptyReads, privateCurrent, privateSoc);
      passed &= header.percentage == 41 && header.charging == (current > 0) && usb == (current > 0) && !emptyReads &&
                privateCurrent == (overlap ? 4u : 2u) && privateSoc == 1;
    }
  }
  // The other X3 controller must still use Wire in the same dual-board binary.
  BoardConfig::ACTIVE = BoardConfig::XTEINK_X3_UC8279;
  emptyReads = privateCurrent = privateSoc = 0;
  milliamps = 80;
  HeaderSample header{};
  xp_native_list_status(&header);
  assert(header.percentage == 41 && header.charging && !privateCurrent && !privateSoc && !emptyReads);
  return passed ? 0 : 1;
}
