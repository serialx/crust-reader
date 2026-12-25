#pragma once

#include <cstdio>
#include <string>
#include <vector>

inline std::vector<std::string> logLines;

template <typename... Args>
void recordLine(const char* origin, const char* format, Args... args) {
  char line[256];
  const int used = std::snprintf(line, sizeof(line), "[%s] ", origin);
  if constexpr (sizeof...(args) == 0) {
    std::snprintf(line + used, sizeof(line) - used, "%s", format);
  } else {
    std::snprintf(line + used, sizeof(line) - used, format, args...);
  }
  logLines.emplace_back(line);
}

#define LOG_DBG(origin, format, ...) recordLine(origin, format __VA_OPT__(, ) __VA_ARGS__)
#define LOG_ERR(origin, format, ...) recordLine(origin, format __VA_OPT__(, ) __VA_ARGS__)
#define LOG_INF(origin, format, ...) recordLine(origin, format __VA_OPT__(, ) __VA_ARGS__)
