#pragma once

#include <xp_app.h>

#include <string>

namespace SyncRequest {
std::string account();
}

inline XpAppText syncText(const char* data, size_t length) { return {reinterpret_cast<const uint8_t*>(data), length}; }
inline XpAppText syncText(const std::string& s) { return syncText(s.data(), s.size()); }

extern "C" {
struct SessionLine {
  int64_t start;
  uint32_t seconds;
  int32_t zone;
  char document[33];
  bool chip;
};
size_t xp_session_encode(char* out, size_t size, const SessionLine* line, XpAppText path, XpAppText title,
                         uint16_t from, uint16_t to);
}
