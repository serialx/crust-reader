#pragma once
#include <ObfuscationUtils.h>
#include <StoreJson.h>
#include <xp_settings.h>

#include <algorithm>
#include <cstring>
#include <memory>
#include <string_view>
#include <vector>

namespace store_bridge {
inline XpStoreBytes bytes(std::string_view value) {
  return {reinterpret_cast<const uint8_t*>(value.data()), value.size()};
}
}  // namespace store_bridge
