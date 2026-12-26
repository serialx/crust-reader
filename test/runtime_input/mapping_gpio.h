#pragma once

#include <xp_hal.h>

#include <cstdint>

// The GPIO sample never advances in a getter. Record each probe in order.
void note(uint32_t value);
struct HalGPIO {
  enum { BTN_BACK, BTN_CONFIRM, BTN_LEFT, BTN_RIGHT, BTN_UP, BTN_DOWN, BTN_POWER };
  uint8_t press{}, release{}, held{}, page{};
  unsigned duration{};
  bool home{}, touch{}, physical{};
  XpHalInputPoll pollRaw() {
    note(400);
    return {};
  }
  bool hasTouch() const { return touch; }
  bool hasHomeKey() const { return home; }
  bool wasHomeKeyPressed() const { return home && (press & 1); }
  bool wasHomeKeyTapped() const { return home && (release & 1); }
  bool wasHomeKeyLongPressed() const { return home && (held & 2); }
  bool isPowerButtonPhysicallyPressed() const { return physical; }
  bool wasAnyPressed() const { return press; }
  bool wasAnyReleased() const { return release; }
  bool wasTouchActivity() const { return touch; }
  bool hasToggleSwitch() const { return page & 1; }
  bool isToggleSwitchOn() const { return page & 2; }
  bool wasUsbStateChanged() const { return page & 4; }
  unsigned getHeldTime() const {
    note(401);
    return duration;
  }
  unsigned getPowerButtonHeldTime() const {
    note(402);
    return duration;
  }
  bool wasPressed(uint8_t b) const {
    note(1000 + b);
    return b < 8 && (press & (1u << b));
  }
  bool wasReleased(uint8_t b) const {
    note(2000 + b);
    return b < 8 && (release & (1u << b));
  }
  bool isPressed(uint8_t b) const {
    note(3000 + b);
    return b < 8 && (held & (1u << b));
  }
  bool isCapacitivePagePressed(uint8_t b) const {
    note(4000 + b);
    return b < 8 && (page & (1u << b));
  }
  template <uint8_t Index>
  bool matchesSlot(uint8_t value) const {
    return Index == value;
  }
};
