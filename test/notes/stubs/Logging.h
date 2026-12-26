#pragma once
#include <cstdio>

#include "HalStorage.h"
inline void noteLog(const char* text) { fixture::card.event(text); }
template <class... Args>
void noteLog(const char* format, Args... args) {
  char buf[128];
  snprintf(buf, sizeof(buf), format, args...);
  fixture::card.event(buf);
}
#define LOG_ERR(tag, ...) noteLog(__VA_ARGS__)
