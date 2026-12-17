#pragma once
#include <xp_http_transfer.h>

#include <vector>

namespace httptransfer {
inline std::vector<int32_t> modes;
inline const XpHttpLeaves& leaves() {
  static const XpHttpRadioLeaves radio{[](int32_t* mode) {
                                         *mode = 1;
                                         return 0;
                                       },
                                       [](int32_t mode) {
                                         modes.push_back(mode);
                                         return 0;
                                       }};
  static const XpHttpLeaves api{nullptr, nullptr, &radio, nullptr, nullptr};
  return api;
}
}  // namespace httptransfer

struct WifiPowerSaveGuard {
  WifiPowerSaveGuard() {}
};
