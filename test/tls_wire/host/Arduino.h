#pragma once
#include <chrono>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <thread>

inline bool accelerateTimeout = false;
inline unsigned long millis() {
  using namespace std::chrono;
  static const auto start = steady_clock::now();
  auto ms = duration_cast<milliseconds>(steady_clock::now() - start).count();
  return accelerateTimeout && ms >= 600 ? ms + 61000 : ms;
}
inline void delay(unsigned ms) { std::this_thread::sleep_for(std::chrono::milliseconds(ms)); }
inline struct {
  operator bool() const { return true; }
  void println(const char* msg) { fprintf(stderr, "%s\n", msg); }
  template <typename... A>
  void printf(const char* fmt, A... args) {
    fprintf(stderr, fmt, args...);
  }
} Serial;
inline struct {
  unsigned getFreeHeap() { return 100000; }
  unsigned getMaxAllocHeap() { return 50000; }
} ESP;
