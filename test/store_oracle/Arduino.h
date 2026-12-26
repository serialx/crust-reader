#pragma once
#include <cstdint>
#include <cstring>
#include <string>

#include "Trace.h"

namespace card {
// Allocations by the host filesystem, observations and diagnostics are not store allocations.
inline bool meter;
struct Pause {
  bool prior = meter;
  Pause() { meter = false; }
  ~Pause() { meter = prior; }
};
}  // namespace card
// Refuse each reserve/concat call like settings_store, independently of host SSO.
struct String : std::string {
  using std::string::string;
  String() = default;
  String(const char* s) {
    card::Pause pause;
    if (!*s) return;
    const auto old = capacity();
    const auto id = attempts++;
    if (id != fail) assign(s);
    ordered::emit(ordered::Construct, id, strlen(s), old, capacity(), id != fail);
  }
  inline static int attempts = 0, fail = -1;
  bool reserve(size_t n) {
    card::Pause pause;
    const auto old = capacity();
    const auto id = attempts++;
    if (id != fail) std::string::reserve(n);
    ordered::emit(ordered::Reserve, id, n, old, capacity(), id != fail);
    return id != fail;
  }
  bool concat(const char* p, size_t n) {
    card::Pause pause;
    const auto old = capacity();
    const auto id = attempts++;
    if (id != fail) append(p, n);
    ordered::emit(ordered::Append, id, n, old, capacity(), id != fail);
    return id != fail;
  }
  bool isEmpty() const { return empty(); }
  friend String operator+(String&& s, const char* suffix) {
    if (!s.concat(suffix, strlen(suffix))) return {};
    return std::move(s);
  }
};
class Stream {};
