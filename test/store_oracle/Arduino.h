#pragma once
#include <cstdint>
#include <cstring>
#include <string>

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
    if (*s && attempts++ != fail) assign(s);
  }
  inline static int attempts = 0, fail = -1;
  bool reserve(size_t n) {
    card::Pause pause;
    if (attempts++ == fail) return false;
    std::string::reserve(n);
    return true;
  }
  bool concat(const char* p, size_t n) {
    card::Pause pause;
    if (attempts++ == fail) return false;
    append(p, n);
    return true;
  }
  bool isEmpty() const { return empty(); }
  friend String operator+(String&& s, const char* suffix) {
    if (!s.concat(suffix, strlen(suffix))) return {};
    return std::move(s);
  }
};
class Stream {};
