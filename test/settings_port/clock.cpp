#include <cstdint>
#include <cstdio>
#include <cstring>

#include "Timezones.h"

struct CrossPointSettings {
  enum { CLOCK_DST_AUTO, CLOCK_DST_ON, CLOCK_DST_OFF };
  uint8_t clockTimezone, clockDst, clockUtcOffsetQ, clockFormat, clockShowInHeader, clockHasBeenSynced;
} SETTINGS;
struct {
  char rule[64];
  void setTimezone(const char* value) { strcpy(rule, value); }
} halClock;

#include "Timezones.cpp.txt"

int main() {
  for (unsigned t = 0; t < 256; ++t) {
    SETTINGS.clockTimezone = t;
    for (unsigned q = 0; q < 256; ++q) {
      SETTINGS.clockUtcOffsetQ = q;
      putchar(timezones::activeIndex());
    }
  }
  for (unsigned t = 0; t < timezones::count(); ++t) {
    const auto& zone = timezones::table()[t];
    printf("%s|%d", zone.name, zone.stdOffsetQ);
    SETTINGS.clockTimezone = t;
    for (unsigned dst = 0; dst < 256; ++dst) {
      SETTINGS.clockDst = dst;
      timezones::applyToClock();
      printf("|%s", halClock.rule);
    }
    puts("");
  }
}
