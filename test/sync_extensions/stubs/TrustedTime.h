#pragma once
#include <xp_hal.h>

#include <cstdint>

namespace fake {
inline int64_t now = 1800000000;
}
namespace trustedtime {
inline const XpHalTimeServices* readerServices() {
  static const XpHalTimeServices services{.now = [] { return fake::now; },
                                          .raise_floor = [](int64_t) { return fake::now; }};
  return &services;
}
inline int64_t trustedNow() { return fake::now; }
}  // namespace trustedtime
