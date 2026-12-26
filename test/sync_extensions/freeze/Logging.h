#pragma once

#include <cstdio>
#include <string_view>

namespace probe {
inline bool leaked;
inline constexpr std::string_view marker = "opaque-47039";
inline void inspect(std::string_view text) {
  if (text.find(marker) != std::string_view::npos) leaked = true;
}
template <typename... Args>
void diagnostic(const char* tag, const char* format, Args... args) {
  char line[512];
  inspect(tag);
  const int n = std::snprintf(line, sizeof(line), format, args...);
  if (n < 0 || size_t(n) >= sizeof(line)) {
    leaked = true;
    return;
  }
  inspect({line, size_t(n)});
}
}  // namespace probe
#define LOG_ERR(...) probe::diagnostic(__VA_ARGS__)
#define LOG_DBG(...) probe::diagnostic(__VA_ARGS__)
#define LOG_INF(...) probe::diagnostic(__VA_ARGS__)
