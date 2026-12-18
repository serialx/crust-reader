#pragma once
#include <xp_hal.h>

#include <ctime>

namespace fake {
inline time_t chipNow = 0;  // 0: no clock chip
}
class HalClock {
 public:
  XpHalClock* readContext(XpHalClockServices& services) const {
    static XpHalClock state;
    state = {fake::chipNow, 1, fake::chipNow != 0, true};
    services = {nullptr, nullptr, []() -> uint32_t { return 1; }};
    return &state;
  }
  uint32_t readAgeMs() const { return 0; }
  bool utcNow(time_t& out) const {
    if (fake::chipNow == 0) return false;
    out = fake::chipNow;
    return true;
  }
};
inline HalClock halClock;
