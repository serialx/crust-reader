#pragma once
#include <ctime>
inline struct Clock {
  bool localTime(tm& out) {
    out.tm_year = 124;
    out.tm_mday = 1;
    return true;
  }
} halClock;
